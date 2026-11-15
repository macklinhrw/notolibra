//! The app tools' hidden check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_AGENT_TOOLS_TEST=1`), in an off-screen window on a scratch
//! vault (`/tmp/notolibra-agent-tools-test-<pid>/Vault`) with the fake
//! Codex (`fake-codex` beside this executable, or `NOTOLIBRA_CODEX_PATH`).
//! No model is called and nothing outside the scratch folder is written.
//!
//! It calls the workspace, notes, search, web and app tools through the
//! host the chats use and checks their answers against the vault; a chat in
//! Ask first is refused a note edit and one in Edit vault makes it, through
//! the fake Codex's real `item/tool/call`; and the Agent tools screen lists
//! the catalogue and runs a tool. Pictures: `native-agent-tools-<state>.png`.
//!
//! The browser tools work on local pages served from the scratch folder on
//! 127.0.0.1 (`browsing::check::serve`; no network): browse, the page's
//! links, text and controls, typing and submitting a form, a click that
//! changes the page, a picture, back, scrolling, saving and bookmarking;
//! a chat in Ask first is refused a click. Then who may act in a tab
//! (`check/ownership.rs`), and the terminal tools (`check/terminal.rs`).

use super::{Args, Call, ToolResult};
use crate::checks::code::check::Driver;
use crate::workspace::{LinkOptions, PaneWorkspace};
use chat_model::Role;
use chat_model::*;
use gpui_kit::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

mod human;
mod ownership;
mod terminal;

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-agent-tools-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(scratch_dir());
    let files = [
        (
            "Ideas/Garden.md",
            "---\ntags:\n  - plants\naliases:\n  - Allotment\n---\n# Garden\n\nEvergreen notes are gardened, not written once.\n\n## Roots\n\nRoots go deep. See [[Seeds]].\n\n## Weeds\n\nPull them early.\n",
        ),
        ("Ideas/Seeds.md", "# Seeds\n\nEvery seed in the [[Garden]] starts small. #plants\n"),
        ("Journal/2026-10-01.md", "# Thursday\n\nWorked in the garden all morning and planted bulbs.\n"),
        ("Welcome.md", "# Welcome\n\nA vault for the tools check.\n"),
        ("Web bookmarks/Rust.md", "---\nurl: \"https://www.rust-lang.org/\"\ndate: \"2026-10-18\"\ntags:\n  - lang\n---\n"),
    ];
    for (path, text) in files {
        let file = vault.join(path);
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        let _ = std::fs::write(file, text);
    }
    let pages = scratch_dir().join("pages");
    let _ = std::fs::create_dir_all(&pages);
    let _ = std::fs::write(pages.join("tools.html"), TOOLS_PAGE);
    let _ = std::fs::write(pages.join("done.html"), "<!doctype html><title>Done page</title><h1>Done</h1><p>The form was sent.</p>");
    // Bot checks: one that clears after 1.5 s, one that stays.
    let _ = std::fs::write(
        pages.join("check.html"),
        r#"<!doctype html><title>Just a moment...</title><body><p>Checking your browser before accessing the site.</p><script>setTimeout(() => { document.title = 'Real page'; document.body.innerHTML = '<h1>The real article</h1><p>The real article is here, long enough to read.</p>'; }, 1500)</script></body>"#,
    );
    let _ = std::fs::write(
        pages.join("stuck.html"),
        "<!doctype html><title>Just a moment...</title><body><p>Verifying you are human. This may take a few seconds.</p></body>",
    );
    for (name, page) in [
        ("wait.html", WAIT_PAGE),
        ("keys.html", KEYS_PAGE),
        ("dialog.html", DIALOG_PAGE),
        ("frame.html", FRAME_PAGE),
        ("inner.html", INNER_PAGE),
    ] {
        let _ = std::fs::write(pages.join(name), page);
    }
    match crate::checks::browsing::check::serve(pages.clone()) {
        Ok(port) => {
            let _ = PORT.set(port);
            // A second frame from another origin (localhost, not 127.0.0.1).
            let _ = std::fs::write(pages.join("frame.html"), FRAME_PAGE.replace("<!--other-->", &format!(r#"<iframe src="http://localhost:{port}/inner2.html" title="Other" style="width: 420px; height: 120px; border: 2px solid #888"></iframe>"#)));
            let _ = std::fs::write(
                pages.join("inner2.html"),
                INNER_PAGE.replace("Inner button", "Other origin button").replace("Inner text waits", "Other text waits"),
            );
        }
        Err(error) => log::error!("agent-tools: can't serve the pages: {error}"),
    }
    vault
}

/// The local pages' port.
static PORT: OnceLock<u16> = OnceLock::new();

fn page_url(name: &str) -> String {
    format!("http://127.0.0.1:{}/{name}", PORT.get().copied().unwrap_or(0))
}

/// A page with prose, links (one twice), a form, a button its own script
/// answers, a select menu and text far down.
const TOOLS_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Tools page</title></head><body>
<h1>The tools page</h1>
<p>This page is for the browser tools check. A needle hides in this sentence, and the agent should find every needle without reading the whole page.</p>
<p>Gardens grow slowly. Evergreen notes are gardened, not written once, and links between them make them more useful over the years.</p>
<p><a href="done.html">Second page</a> · <a href="https://example.com/elsewhere">Elsewhere</a> · <a href="done.html">Second page again</a></p>
<form action="done.html" method="get"><label for="q">Search words</label> <input id="q" name="q" placeholder="Type here"> <button type="submit">Go</button></form>
<p><button id="press" onclick="document.getElementById('out').textContent = 'Clicked by the agent'">Press me</button> <span id="out">Not pressed</span></p>
<p><label>Size <select id="size"><option>Small</option><option>Medium</option><option>Large</option></select></label></p>
<div style="height: 3000px"></div>
<p id="deep">Deep text at the bottom of the page.</p>
</body></html>"#;

/// Text that arrives 800 ms after the page loads, with a button.
const WAIT_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Wait page</title></head><body><h1>Searching…</h1>
<script>setTimeout(() => document.body.insertAdjacentHTML('beforeend', '<p>Results are ready</p><button>Load more results</button>'), 800)</script>
</body></html>"#;

/// A modal Escape closes, a form Enter submits and an editor, each saying
/// whether the key events were trusted (real ones are).
const KEYS_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Keys page</title></head><body>
<div id="modal" style="position: fixed; inset: 40px; background: #eef; border: 2px solid #446; padding: 20px">Modal is open <button onclick="document.getElementById('modal').remove()">Close</button></div>
<form id="f"><label for="q">Query</label> <input id="q"></form>
<p><span>Editor</span><div id="editor" contenteditable="true" aria-label="Editor" style="border: 1px solid #999; min-height: 2em"></div></p>
<p id="log"></p>
<script>
const log = (t) => { document.getElementById('log').textContent += t + '. '; };
document.addEventListener('keydown', (e) => { const m = document.getElementById('modal'); if (e.key === 'Escape' && m) { m.remove(); log('Escape closed the modal, trusted ' + e.isTrusted); } });
let enter = null;
document.getElementById('q').addEventListener('keydown', (e) => { if (e.key === 'Enter') enter = e.isTrusted; });
document.getElementById('f').addEventListener('submit', (e) => { e.preventDefault(); log('Submitted ' + document.getElementById('q').value + ', trusted ' + enter); });
document.getElementById('editor').addEventListener('beforeinput', (e) => { if (!window.typed) { window.typed = true; log('Editor input trusted ' + e.isTrusted); } });
</script></body></html>"#;

/// A confirm and a prompt, whose answers the page shows.
const DIALOG_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Dialog page</title></head><body>
<button onclick="document.getElementById('out').textContent = confirm('Delete the item?') ? 'Answer: confirmed' : 'Answer: cancelled'">Delete item</button>
<button onclick="document.getElementById('out').textContent = 'Name: ' + prompt('Your name?', 'Ann')">Ask name</button>
<p id="out">No answer yet</p></body></html>"#;

/// A same-origin frame with a button.
const FRAME_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Frame page</title></head><body>
<h1>Outer page</h1><iframe src="inner.html" title="Inner" style="width: 420px; height: 160px; border: 2px solid #888"></iframe><!--other--></body></html>"#;

const INNER_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Inner</title></head><body>
<button onclick="document.getElementById('said').textContent = 'Inner button pressed'">Inner button</button><p id="said">Inner text waits</p></body></html>"#;

fn fake_codex() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NOTOLIBRA_CODEX_PATH") {
        return Some(PathBuf::from(path));
    }
    let beside = std::env::current_exe().ok()?.parent()?.join("fake-codex");
    beside.is_file().then_some(beside)
}

async fn call(vault: &Path, name: &str, args: Value, chat: Option<&str>, cx: &mut AsyncApp) -> ToolResult {
    let call = Call { name: name.into(), args: Args::from_value(&args), vault: vault.to_owned(), chat: chat.map(str::to_owned) };
    let task = cx.update(|cx| super::host::run(call, cx));
    task.await
}

/// A call that may wait on the window (a page loading), drawing frames
/// meanwhile: the check's window is drawn only when asked.
async fn call_drawn(d: &Driver, vault: &Path, name: &str, args: Value, chat: Option<&str>, cx: &mut AsyncApp) -> ToolResult {
    let call = Call { name: name.into(), args: Args::from_value(&args), vault: vault.to_owned(), chat: chat.map(str::to_owned) };
    let task = cx.update(|cx| super::host::run(call, cx));
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot = answer.clone();
    cx.spawn(async move |_| *slot.borrow_mut() = Some(task.await)).detach();
    d.until(40_000, cx, |_| answer.borrow().is_some()).await;
    answer.borrow_mut().take().unwrap_or_else(|| ToolResult::failed("the check timed out"))
}

/// The ref page_elements gave the element whose line holds `label`.
fn element_ref(listing: &str, label: &str) -> Option<i64> {
    element_ref_text(listing, label)?.parse().ok()
}

/// The same, as written (`14`, or `f7:3` in a frame).
fn element_ref_text(listing: &str, label: &str) -> Option<String> {
    let line = listing.lines().find(|l| l.starts_with('[') && l.contains(label))?;
    Some(line.strip_prefix('[')?.split(']').next()?.to_owned())
}

/// Waiting, keys, dialogs and frames (October 22, 2026: after T3 Code's
/// preview browser).
async fn browser_more_steps(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    // Waiting: text a page adds after it loads.
    let opened = call_drawn(d, vault, "browse", json!({ "url": page_url("wait.html"), "wait_for": "results are ready" }), None, cx).await;
    d.ok(
        "browse with wait_for waits for text the page adds later",
        opened.success && opened.text.contains("“results are ready” appeared"),
        &opened.text,
    );
    let reloaded = call_drawn(d, vault, "navigate_tab", json!({ "action": "reload" }), None, cx).await;
    let waited = call_drawn(d, vault, "wait_for_page", json!({ "text": "Results are READY", "timeout_ms": 5000 }), None, cx).await;
    let element = call_drawn(d, vault, "wait_for_page", json!({ "query": "load more" }), None, cx).await;
    d.ok(
        "wait_for_page waits for text, and for an element it lists with its ref",
        reloaded.success
            && waited.success
            && waited.text.contains("appeared")
            && element.success
            && element.text.contains("button “Load more results”"),
        format!("{} / {} / {}", reloaded.text, waited.text, element.text),
    );
    let started = Instant::now();
    let absent = call_drawn(d, vault, "wait_for_page", json!({ "text": "Never on this page", "timeout_ms": 700 }), None, cx).await;
    let took = started.elapsed().as_millis();
    d.ok(
        "wait_for_page times out cleanly, saying what the page shows",
        !absent.success && absent.text.contains("Waited") && absent.text.contains("Results are ready") && took < 3000,
        format!("{} ({took} ms)", absent.text),
    );

    // Keys: real presses the page trusts.
    let keys = call_drawn(d, vault, "browse", json!({ "url": page_url("keys.html") }), None, cx).await;
    let escape = call_drawn(d, vault, "press_key", json!({ "key": "Escape" }), None, cx).await;
    let log = call_drawn(d, vault, "find_in_page", json!({ "query": "Escape closed the modal, trusted true" }), None, cx).await;
    d.ok(
        "press_key Escape closes the page's modal, as a trusted key event",
        keys.success && escape.success && escape.text.contains("Pressed Escape") && log.text.contains("1 match"),
        format!("{} / {}", escape.text, log.text),
    );
    let elements = call_drawn(d, vault, "page_elements", json!({}), None, cx).await;
    let (query, editor) = (element_ref(&elements.text, "“Query”"), element_ref(&elements.text, "“Editor”"));
    let typed =
        call_drawn(d, vault, "type_on_page", json!({ "ref": query.unwrap_or(0), "text": "hello keys", "submit": true }), None, cx).await;
    let submitted = call_drawn(d, vault, "find_in_page", json!({ "query": "Submitted hello keys, trusted true" }), None, cx).await;
    d.ok(
        "type_on_page's submit is a real Enter the form gets",
        typed.success && typed.text.contains("real key press") && submitted.text.contains("1 match"),
        format!("{} / {}", typed.text, submitted.text),
    );
    let real =
        call_drawn(d, vault, "type_on_page", json!({ "ref": editor.unwrap_or(0), "text": "typed by keys", "real_keys": true }), None, cx)
            .await;
    let trusted = call_drawn(d, vault, "find_in_page", json!({ "query": "Editor input trusted true" }), None, cx).await;
    d.ok(
        "type_on_page with real_keys types into an editor as trusted input",
        real.success && real.text.contains("“typed by keys”") && trusted.text.contains("1 match"),
        format!("{} / {}", real.text, trusted.text),
    );
    let unknown = call_drawn(d, vault, "press_key", json!({ "key": "Hyper" }), None, cx).await;
    d.ok(
        "press_key refuses a key it doesn't know, saying which it does",
        !unknown.success && unknown.text.contains("ArrowUp"),
        &unknown.text,
    );
    d.shot("keys", None, cx).await;

    // Dialogs: reported, blocking acting tools, answered.
    let opened = call_drawn(d, vault, "browse", json!({ "url": page_url("dialog.html") }), None, cx).await;
    let elements = call_drawn(d, vault, "page_elements", json!({}), None, cx).await;
    let (delete, ask) = (element_ref(&elements.text, "“Delete item”"), element_ref(&elements.text, "“Ask name”"));
    let clicked = call_drawn(d, vault, "click_on_page", json!({ "ref": delete.unwrap_or(0) }), None, cx).await;
    d.ok(
        "a click that opens a confirm says a dialog is open",
        opened.success && clicked.success && clicked.text.contains("A dialog is open") && clicked.text.contains("“Delete the item?”"),
        &clicked.text,
    );
    let user_sees = d.with_window(cx, |window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(false);
    d.shot("dialog", None, cx).await;
    let read = call_drawn(d, vault, "page_elements", json!({}), None, cx).await;
    let again = call_drawn(d, vault, "click_on_page", json!({ "ref": delete.unwrap_or(0) }), None, cx).await;
    d.ok(
        "while it waits, reading says the page is paused and clicking is refused",
        user_sees && !read.success && read.text.contains("paused by a confirm") && !again.success && again.text.contains("answer_dialog"),
        format!("{user_sees} / {} / {}", read.text, again.text),
    );
    let dismissed = call_drawn(d, vault, "answer_dialog", json!({ "accept": false }), None, cx).await;
    d.frames(100, cx).await;
    let closed = !d.with_window(cx, |window, cx| gpui_kit::component::WindowExt::has_active_dialog(window, cx)).unwrap_or(true);
    let cancelled = call_drawn(d, vault, "find_in_page", json!({ "query": "Answer: cancelled" }), None, cx).await;
    d.ok(
        "answer_dialog dismisses it: the page gets false and the user's dialog closes",
        dismissed.success && dismissed.text.contains("Dismissed a confirm") && closed && cancelled.text.contains("1 match"),
        format!("{} / closed {closed} / {}", dismissed.text, cancelled.text),
    );
    call_drawn(d, vault, "click_on_page", json!({ "ref": delete.unwrap_or(0) }), None, cx).await;
    let accepted = call_drawn(d, vault, "answer_dialog", json!({ "accept": true }), None, cx).await;
    let confirmed = call_drawn(d, vault, "find_in_page", json!({ "query": "Answer: confirmed" }), None, cx).await;
    call_drawn(d, vault, "click_on_page", json!({ "ref": ask.unwrap_or(0) }), None, cx).await;
    let named = call_drawn(d, vault, "answer_dialog", json!({ "accept": true, "text": "Bo" }), None, cx).await;
    let name = call_drawn(d, vault, "find_in_page", json!({ "query": "Name: Bo" }), None, cx).await;
    let none = call_drawn(d, vault, "answer_dialog", json!({ "accept": true }), None, cx).await;
    d.ok(
        "answer_dialog accepts a confirm and answers a prompt with text",
        accepted.success
            && confirmed.text.contains("1 match")
            && named.text.contains("Answered “Bo”")
            && name.text.contains("1 match")
            && !none.success,
        format!("{} / {} / {} / {} / {}", accepted.text, confirmed.text, named.text, name.text, none.text),
    );

    // Frames: an iframe's button, found and clicked.
    // The cross-origin frame loads in its own process, after the page.
    let framed = call_drawn(d, vault, "browse", json!({ "url": page_url("frame.html"), "wait_for": "other text waits" }), None, cx).await;
    d.ok(
        "browse's wait_for sees text in a cross-origin frame",
        framed.text.contains("appeared") && framed.text.contains("in a frame showing localhost"),
        &framed.text,
    );
    let elements = call_drawn(d, vault, "page_elements", json!({}), None, cx).await;
    let inner = element_ref_text(&elements.text, "“Inner button”");
    d.ok(
        "page_elements lists a frame's elements with frame refs",
        inner.as_deref().is_some_and(|r| r.starts_with('f') && r.contains(':')) && elements.text.contains("In a frame showing 127.0.0.1"),
        &elements.text,
    );
    let clicked = call_drawn(d, vault, "click_on_page", json!({ "ref": inner.clone().unwrap_or_default() }), None, cx).await;
    let pressed = call_drawn(d, vault, "find_in_page", json!({ "query": "Inner button pressed" }), None, cx).await;
    d.ok(
        "click_on_page clicks a button inside a frame (a real click), and find_in_page reads the frame",
        clicked.success
            && clicked.text.contains("a real click")
            && pressed.text.contains("1 match")
            && pressed.text.contains("(in a frame"),
        format!("{} / {}", clicked.text, pressed.text),
    );
    let other = element_ref_text(&elements.text, "“Other origin button”");
    let clicked = call_drawn(d, vault, "click_on_page", json!({ "ref": other.clone().unwrap_or_default() }), None, cx).await;
    let pressed = call_drawn(d, vault, "find_in_page", json!({ "query": "Other origin button pressed" }), None, cx).await;
    d.ok(
        "a cross-origin frame's button is listed and clicked (a real click)",
        other.as_deref().is_some_and(|r| r.starts_with('f'))
            && clicked.success
            && clicked.text.contains("a real click")
            && pressed.text.contains("1 match"),
        format!("{other:?} / {} / {}", clicked.text, pressed.text),
    );
    let links = call_drawn(d, vault, "wait_for_page", json!({ "text": "inner button pressed", "timeout_ms": 1000 }), None, cx).await;
    d.ok("wait_for_page sees text inside a frame", links.success && links.text.contains("in a frame"), &links.text);
    d.shot("frame", None, cx).await;
}

async fn browser_steps(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    let page = page_url("tools.html");
    let started = Instant::now();
    let browsed = call_drawn(d, vault, "browse", json!({ "url": page }), None, cx).await;
    log::info!("agent-tools: browse took {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
    d.ok(
        "browse opens a page in a new tab and reads it as Markdown",
        browsed.success && browsed.text.contains("“Tools page”") && browsed.text.contains("Evergreen notes are gardened"),
        &browsed.text,
    );
    let tab = d.read(cx, |ws, _| ws.pane_showing_for_test(&page));
    d.ok("the page shows in a web tab", tab.is_some(), "no tab");
    let Some(tab) = tab else { return };
    d.frames(300, cx).await;

    let links = call_drawn(d, vault, "page_links", json!({}), None, cx).await;
    d.ok(
        "page_links lists each address once, with its text",
        links.success
            && links.text.contains("2 links")
            && links.text.contains(&format!("Second page — {}", page_url("done.html")))
            && links.text.contains("Elsewhere — https://example.com/elsewhere"),
        &links.text,
    );
    let found = call_drawn(d, vault, "find_in_page", json!({ "query": "NEEDLE" }), None, cx).await;
    d.ok(
        "find_in_page finds each match with its context",
        found.success && found.text.contains("2 matches") && found.text.contains("A **needle** hides"),
        &found.text,
    );

    let elements = call_drawn(d, vault, "page_elements", json!({}), None, cx).await;
    let (field, button, size) =
        (element_ref(&elements.text, "“Search words”"), element_ref(&elements.text, "“Press me”"), element_ref(&elements.text, "select"));
    d.ok(
        "page_elements numbers the fields, buttons and menus with their labels",
        elements.success
            && field.is_some()
            && button.is_some()
            && size.is_some()
            && elements.text.contains("placeholder “Type here”")
            && elements.text.contains("options: Small | Medium | Large"),
        &elements.text,
    );
    let filtered = call_drawn(d, vault, "page_elements", json!({ "query": "press" }), None, cx).await;
    d.ok(
        "page_elements filters by a query",
        filtered.success && filtered.text.starts_with("1 interactive element") && filtered.text.contains("Press me"),
        &filtered.text,
    );

    let picture = call_drawn(d, vault, "view_web_page", json!({ "tab": tab }), None, cx).await;
    let size_of = picture.images.first().and_then(|i| {
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD.decode(&i.data).ok()?;
        image::load_from_memory(&png).ok().map(|i| (i.width(), i.height()))
    });
    d.ok(
        "view_web_page gives a picture of the page",
        picture.success && size_of.is_some_and(|(w, h)| w > 200 && w <= 1600 && h > 100),
        format!("{} {size_of:?}", picture.text),
    );

    let clicked = call_drawn(d, vault, "click_on_page", json!({ "ref": button.unwrap_or(0) }), None, cx).await;
    let answered = call_drawn(d, vault, "find_in_page", json!({ "query": "Clicked by the agent" }), None, cx).await;
    d.ok(
        "click_on_page presses a button the page answers (a real click), without navigating",
        clicked.success
            && clicked.text.contains("(a real click)")
            && clicked.text.contains("No navigation")
            && answered.text.contains("1 match"),
        format!("{} / {}", clicked.text, answered.text),
    );
    let chosen = call_drawn(d, vault, "type_on_page", json!({ "ref": size.unwrap_or(0), "text": "large" }), None, cx).await;
    d.ok("type_on_page chooses a select menu's option", chosen.success && chosen.text.contains("“Large”"), &chosen.text);
    let gone = call_drawn(d, vault, "click_on_page", json!({ "ref": 9999 }), None, cx).await;
    d.ok("an unknown ref fails with a hint", !gone.success && gone.text.contains("page_elements"), &gone.text);

    let typed =
        call_drawn(d, vault, "type_on_page", json!({ "ref": field.unwrap_or(0), "text": "hello tools", "submit": true }), None, cx).await;
    d.ok(
        "type_on_page fills a field and submits its form",
        typed.success
            && typed.text.contains("“hello tools”")
            && typed.text.contains("done.html?q=hello+tools")
            && typed.text.contains("“Done page”"),
        &typed.text,
    );

    let back = call_drawn(d, vault, "navigate_tab", json!({ "tab": tab, "action": "back" }), None, cx).await;
    d.ok("navigate_tab goes back", back.success && back.text.contains("“Tools page”"), &back.text);

    let bottom = call_drawn(d, vault, "scroll_page", json!({ "to": "bottom" }), None, cx).await;
    let top = call_drawn(d, vault, "scroll_page", json!({ "to": "top" }), None, cx).await;
    let text = call_drawn(d, vault, "scroll_page", json!({ "text": "Deep text" }), None, cx).await;
    d.ok(
        "scroll_page goes to the bottom, the top and a text",
        bottom.text.contains("at the bottom")
            && top.text.contains("at the top")
            && text.success
            && text.text.contains("to “Deep text”")
            && !text.text.contains("at the top"),
        format!("{} / {} / {}", bottom.text, top.text, text.text),
    );
    d.shot("browser", None, cx).await;

    let downloads = call_drawn(d, vault, "web_downloads", json!({}), None, cx).await;
    d.ok("web_downloads answers", downloads.success, &downloads.text);

    // Bookmarks first: a saved page's note carries its address too, so it
    // would be the page's bookmark (as for the star).
    let ready = d.until(5000, cx, |_| crate::browsing::notes::index().is_some()).await.is_some();
    let marked = call_drawn(d, vault, "add_bookmark", json!({ "tags": ["tools"] }), None, cx).await;
    let again = call_drawn(d, vault, "add_bookmark", json!({ "tab": tab, "tags": "#check, tools" }), None, cx).await;
    let bookmark = crate::browsing::notes::index().and_then(|i| i.notes_for(&page).into_iter().next());
    d.ok(
        "add_bookmark makes the page's bookmark note, then adds tags to it",
        ready
            && marked.success
            && marked.text.contains("Bookmarked")
            && again.text.contains("bookmarked already")
            && again.text.contains("#check")
            && bookmark.as_ref().is_some_and(|b| {
                b.path.starts_with("Web bookmarks/") && b.tags.contains(&"tools".to_owned()) && b.tags.contains(&"check".to_owned())
            }),
        format!("{} / {} / {bookmark:?}", marked.text, again.text),
    );
    let other = call_drawn(d, vault, "add_bookmark", json!({ "url": page_url("done.html"), "title": "The done page" }), None, cx).await;
    d.ok(
        "add_bookmark bookmarks an address with a title",
        other.success && vault.join("Web bookmarks/The done page.md").is_file(),
        &other.text,
    );

    let saved = call_drawn(d, vault, "save_web_page", json!({}), None, cx).await;
    let note = saved.text.split("as the note ").nth(1).and_then(|rest| rest.split(" (link").next()).map(|path| vault.join(path));
    d.ok(
        "save_web_page saves the page as a note",
        saved.success
            && note
                .as_ref()
                .is_some_and(|n| std::fs::read_to_string(n).is_ok_and(|t| t.contains("Evergreen notes") && t.contains("needle"))),
        format!("{} {note:?}", saved.text),
    );
    browser_more_steps(d, vault, cx).await;
    human::steps(d, vault, cx).await;
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("agent-tools", workspace, window, path, cx) else {
        log::error!("agent-tools: no window");
        return;
    };
    let Some(codex) = fake_codex() else {
        log::error!(
            "agent-tools: FAIL no fake-codex (build it with `cargo build -p chat_runtime --bin fake-codex`, or set NOTOLIBRA_CODEX_PATH)"
        );
        return;
    };
    let scratch = scratch_dir();
    // SAFETY: set before the chat runtime starts; nothing reads them concurrently.
    unsafe {
        std::env::set_var("NOTOLIBRA_CHAT_STORE", scratch.join("chats"));
        std::env::set_var("NOTOLIBRA_CODEX_PATH", &codex);
        std::env::set_var("FAKE_CODEX_LOG", scratch.join("codex.jsonl"));
        std::env::set_var("FAKE_CODEX_HOME", scratch.join("codex-threads"));
    }
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let index = crate::index::of(&vault);
    let ready = d.until(5000, cx, |_| index.ready()).await.is_some();
    d.ok("the vault is indexed", ready, "not ready");

    // Workspace: a note open, then the tabs and its contents.
    let garden = vault.join("Ideas/Garden.md");
    d.act(cx, |ws, window, cx| ws.open_note(&garden, None, LinkOptions { keep: true, ..Default::default() }, None, false, window, cx));
    d.frames(500, cx).await;
    let tabs = call(&vault, "list_tabs", json!({}), None, cx).await;
    d.ok(
        "list_tabs lists the open note, focused",
        tabs.success && tabs.text.lines().any(|l| l.starts_with('✱') && l.contains("note") && l.contains("Garden")),
        &tabs.text,
    );
    let tab = call(&vault, "read_tab", json!({}), None, cx).await;
    d.ok(
        "read_tab reads the focused note",
        tab.success && tab.text.contains("Ideas/Garden.md") && tab.text.contains("Evergreen notes"),
        &tab.text,
    );

    // Notes.
    let note = call(&vault, "read_note", json!({ "note": "[[Garden#Roots]]" }), None, cx).await;
    d.ok(
        "read_note reads a heading's section from a wiki link",
        note.success && note.text.contains("Roots go deep") && !note.text.contains("Pull them"),
        &note.text,
    );
    let alias = call(&vault, "read_note", json!({ "note": "Allotment", "from_line": 7, "to_line": 8 }), None, cx).await;
    d.ok(
        "read_note follows an alias and reads a line range",
        alias.success && alias.text.contains("lines 7–8") && alias.text.contains("Garden"),
        &alias.text,
    );
    let info = call(&vault, "note_info", json!({ "note": "Ideas/Garden.md" }), None, cx).await;
    d.ok(
        "note_info gives tags, aliases, headings with lines, links and backlinks",
        info.success
            && info.text.contains("#plants")
            && info.text.contains("Allotment")
            && info.text.contains("Roots")
            && info.text.contains("Seeds → [[Ideas/Seeds]]")
            && info.text.contains("linked from 1 note"),
        &info.text,
    );
    let linked = call(&vault, "linked_mentions", json!({ "note": "Garden" }), None, cx).await;
    d.ok(
        "linked_mentions finds the note that links to it, with the text",
        linked.success && linked.text.contains("[[Ideas/Seeds]]") && linked.text.contains("starts small"),
        &linked.text,
    );
    let unlinked = call(&vault, "unlinked_mentions", json!({ "note": "Garden" }), None, cx).await;
    d.ok(
        "unlinked_mentions finds the note that names it without a link",
        unlinked.success && unlinked.text.contains("Journal/2026-10-01") && !unlinked.text.contains("[[Ideas/Seeds]]"),
        &unlinked.text,
    );
    let link = call(&vault, "resolve_link", json!({ "link": "[[Seeds]]" }), None, cx).await;
    d.ok("resolve_link follows a wiki link", link.success && link.text.contains("Ideas/Seeds.md"), &link.text);
    let missing = call(&vault, "read_note", json!({ "note": "Nowhere" }), None, cx).await;
    d.ok("a missing note fails with a hint", !missing.success && missing.text.contains("search_vault"), &missing.text);
    let listed = call(&vault, "list_notes", json!({ "folder": "Ideas", "sort": "name" }), None, cx).await;
    d.ok(
        "list_notes lists a folder by name",
        listed.success && listed.text.contains("2 items") && listed.text.find("Garden") < listed.text.find("Seeds"),
        &listed.text,
    );
    let tags = call(&vault, "list_tags", json!({}), None, cx).await;
    let tagged = call(&vault, "list_tags", json!({ "tag": "#plants" }), None, cx).await;
    d.ok(
        "list_tags counts tags and lists a tag's notes",
        tags.text.contains("#plants (2)") && tagged.text.contains("[[Ideas/Garden]]") && tagged.text.contains("[[Ideas/Seeds]]"),
        format!("{} / {}", tags.text, tagged.text),
    );

    // Search.
    let found = call(&vault, "search_vault", json!({ "query": "evergreen" }), None, cx).await;
    d.ok("search_vault finds the passage with its line", found.success && found.text.contains("[[Ideas/Garden]] line 9"), &found.text);
    let scoped = call(&vault, "search_vault", json!({ "query": "garden", "folder": "Journal", "kind": "blocks" }), None, cx).await;
    d.ok(
        "search_vault keeps to a folder",
        scoped.success && scoped.text.contains("Journal/2026-10-01") && !scoped.text.contains("Ideas/"),
        &scoped.text,
    );

    // Writing.
    let created =
        call(&vault, "create_note", json!({ "title": "Compost", "folder": "Ideas", "content": "Leaves rot into soil.\n" }), None, cx).await;
    let compost = std::fs::read_to_string(vault.join("Ideas/Compost.md")).unwrap_or_default();
    d.ok(
        "create_note writes the note with the vault's properties",
        created.success && compost.starts_with("---") && compost.contains("Leaves rot into soil."),
        format!("{} / {compost}", created.text),
    );
    let appended = call(&vault, "edit_note", json!({ "note": "Compost", "append": "Turn it weekly." }), None, cx).await;
    d.ok(
        "edit_note appends to a closed note's file",
        appended.success && std::fs::read_to_string(vault.join("Ideas/Compost.md")).unwrap_or_default().ends_with("Turn it weekly."),
        &appended.text,
    );
    let edited =
        call(&vault, "edit_note", json!({ "note": "Garden", "find": "Pull them early.", "replace": "Pull them while small." }), None, cx)
            .await;
    let shown = d.read(cx, |ws, cx| ws.first_note().and_then(|n| n.read(cx).chat_text(cx)).map(|(t, _)| t)).unwrap_or_default();
    d.ok(
        "edit_note changes an open note in its editor",
        edited.success && edited.text.contains("open editor") && shown.contains("Pull them while small."),
        format!("{} / {shown}", edited.text),
    );
    let twice = call(&vault, "edit_note", json!({ "note": "Garden", "find": "Roots", "replace": "x" }), None, cx).await;
    d.ok("edit_note refuses text that isn't there once", !twice.success && twice.text.contains("occurs 2 times"), &twice.text);

    // Web.
    let bookmarks = call(&vault, "browser_bookmarks", json!({ "query": "rust" }), None, cx).await;
    d.ok(
        "browser_bookmarks finds a bookmark note",
        bookmarks.success && bookmarks.text.contains("https://www.rust-lang.org/") || bookmarks.text.contains("aren't loaded"),
        &bookmarks.text,
    );
    let history = call(&vault, "browser_history", json!({ "days": 7 }), None, cx).await;
    d.ok("browser_history answers", history.success, &history.text);
    browser_steps(&mut d, &vault, cx).await;
    ownership::steps(&mut d, &vault, cx).await;
    terminal::steps(&mut d, &vault, cx).await;

    // App.
    let opened = call(&vault, "open_in_app", json!({ "target": "[[Seeds]]" }), None, cx).await;
    d.frames(500, cx).await;
    let seeds_open = d.read(cx, |ws, _| {
        ws.ordered_panes().into_iter().any(|id| ws.pane(&id).is_some_and(|p| p.resource.as_deref() == Some("Ideas/Seeds.md")))
    });
    d.ok("open_in_app shows the note in a tab", opened.success && seeds_open, &opened.text);
    let nowhere = call(&vault, "open_in_app", json!({ "target": "[[Nowhere]]" }), None, cx).await;
    d.ok("open_in_app creates nothing for a missing note", !nowhere.success && !vault.join("Nowhere.md").exists(), &nowhere.text);
    d.shot("opened", None, cx).await;

    // Chats: permission by effect, through the fake Codex's item/tool/call.
    let hub = cx.update(|cx| crate::chat::hub(&vault, cx));
    if let Some(hub) = hub {
        let ask = "a9e17001-0000-4000-8000-000000000001";
        let edit = "a9e17001-0000-4000-8000-000000000002";
        for (id, mode) in [(ask, RuntimeMode::ApprovalRequired), (edit, RuntimeMode::AutoAcceptEdits)] {
            cx.update(|cx| {
                hub.update(cx, |hub, cx| {
                    hub.command(Command::Create { id: id.into(), settings: SettingsPatch { mode: Some(mode), ..Default::default() } }, cx)
                })
            });
            let text = r#"TOOL edit_note {"note":"Welcome","append":"Edited by the chat."} TOOL list_tabs {}"#;
            cx.update(|cx| {
                hub.update(cx, |hub, cx| {
                    hub.command(
                        Command::Send {
                            thread: id.into(),
                            client_id: format!("{id}-u1"),
                            text: text.into(),
                            context: Vec::new(),
                            workspace: None,
                        },
                        cx,
                    )
                })
            });
        }
        let idle = |cx: &mut AsyncApp, id: &str| {
            cx.update(|cx| {
                hub.read(cx).service.engine().thread(id).is_some_and(|t| {
                    !t.record.meta.status.busy() && t.record.messages.iter().filter(|m| m.role == Role::Assistant).count() >= 3
                })
            })
        };
        let done = d.until(15000, cx, |cx| idle(cx, ask) && idle(cx, edit)).await.is_some();
        let replies = |cx: &mut AsyncApp, id: &str| {
            cx.update(|cx| {
                hub.read(cx)
                    .service
                    .engine()
                    .thread(id)
                    .map(|t| t.record.messages.iter().filter(|m| m.role == Role::Assistant).map(|m| m.text.clone()).collect::<Vec<_>>())
                    .unwrap_or_default()
            })
        };
        let activities = |cx: &mut AsyncApp, id: &str| {
            cx.update(|cx| {
                hub.read(cx)
                    .service
                    .engine()
                    .thread(id)
                    .map(|t| {
                        t.record
                            .activities
                            .iter()
                            .map(|a| (a.title.clone(), a.status, a.output.clone().unwrap_or_default()))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            })
        };
        let (ask_replies, edit_replies) = (replies(cx, ask), replies(cx, edit));
        let welcome = std::fs::read_to_string(vault.join("Welcome.md")).unwrap_or_default();
        d.ok(
            "a chat in Ask first is refused a note edit, and told why",
            done && ask_replies.iter().any(|r| r == "Tool edit_note failed.")
                && activities(cx, ask).iter().any(|(_, s, out)| *s == ActivityStatus::Failed && out.contains("Ask first")),
            format!("{ask_replies:?} {:?}", activities(cx, ask)),
        );
        d.ok(
            "a chat in Edit vault makes it",
            edit_replies.iter().any(|r| r == "Tool edit_note answered.") && welcome.contains("Edited by the chat."),
            format!("{edit_replies:?} {welcome:?}"),
        );
        let click = call(&vault, "click_on_page", json!({ "ref": 1 }), Some(ask), cx).await;
        let look = call(&vault, "page_links", json!({}), Some(ask), cx).await;
        d.ok(
            "a chat in Ask first is refused a click on a page but may read it",
            !click.success && click.text.contains("Ask first") && look.success,
            format!("{} / {}", click.text, look.text),
        );
        // A picture kept with the chat, and the Markdown that shows it.
        let saved = call_drawn(&d, &vault, "view_web_page", json!({ "save": true }), Some(edit), cx).await;
        let folder = cx.update(|cx| crate::chat::chat_images_dir(&vault, edit, cx));
        let file = saved.text.split("(<").nth(1).and_then(|rest| rest.split(">)").next()).map(PathBuf::from);
        let decoded = file.as_ref().and_then(|f| image::open(f).ok()).map(|i| (i.width(), i.height()));
        d.ok(
            "view_web_page with save keeps the PNG in the chat's image folder and gives the Markdown",
            saved.success
                && saved.images.len() == 1
                && file.as_ref().zip(folder.as_ref()).is_some_and(|(f, dir)| f.starts_with(dir))
                && decoded.is_some_and(|(w, _)| w > 200)
                && saved.text.contains("!["),
            format!("{} {folder:?} {decoded:?}", saved.text),
        );
        let unsaved = call(&vault, "view_web_page", json!({ "save": true }), None, cx).await;
        d.ok("save without a chat is refused, saying why", !unsaved.success && unsaved.text.contains("chat"), &unsaved.text);
        // The work log knows the site a web tool worked on.
        let sited = "a9e17001-0000-4000-8000-000000000003";
        cx.update(|cx| {
            hub.update(cx, |hub, cx| {
                hub.command(
                    Command::Create {
                        id: sited.into(),
                        settings: SettingsPatch { mode: Some(RuntimeMode::AutoAcceptEdits), ..Default::default() },
                    },
                    cx,
                )
            })
        });
        let text = format!(r#"TOOL page_links {{"tab":"{}"}}"#, page_url("tools.html"));
        cx.update(|cx| {
            hub.update(cx, |hub, cx| {
                hub.command(
                    Command::Send { thread: sited.into(), client_id: format!("{sited}-u1"), text, context: Vec::new(), workspace: None },
                    cx,
                )
            })
        });
        d.until(15000, cx, |cx| {
            cx.update(|cx| {
                hub.read(cx).service.engine().thread(sited).is_some_and(|t| {
                    !t.record.meta.status.busy() && t.record.messages.iter().filter(|m| m.role == Role::Assistant).count() >= 2
                })
            })
        })
        .await;
        let sites: Vec<Option<String>> = cx.update(|cx| {
            hub.read(cx)
                .service
                .engine()
                .thread(sited)
                .map(|t| t.record.activities.iter().map(|a| a.site.clone()).collect())
                .unwrap_or_default()
        });
        d.ok(
            "a web tool's work-log row carries the page's address (for its icon)",
            sites.iter().any(|s| s.as_deref() == Some(page_url("tools.html").as_str())),
            format!("{sites:?}"),
        );
        let titles: Vec<String> = activities(cx, edit).into_iter().map(|(t, _, _)| t).collect();
        d.ok(
            "the work log names the calls from the catalogue",
            titles.contains(&"Edited Welcome".to_owned()) && titles.contains(&"Checked the open tabs".to_owned()),
            format!("{titles:?}"),
        );
        let start = std::fs::read_to_string(scratch.join("codex.jsonl")).unwrap_or_default();
        let offered = start
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|e| e["method"] == "thread/start")
            .map(|e| e["params"]["dynamicTools"][0]["tools"].as_array().map(|t| t.len()).unwrap_or(0))
            .unwrap_or(0);
        // Everything but Learn's tools, which only Learn's lesson agents get.
        let chat_tools = super::catalogue().iter().filter(|t| t.category.offered_in(false)).count();
        d.ok("Codex is offered the Chat applet's whole catalogue", offered == chat_tools, format!("{offered} of {chat_tools}"));
    } else {
        d.ok("the chat hub opens", false, "no hub");
    }

    // The developer screen.
    let screen = d.act(cx, |ws, window, cx| ws.open_tool("agent-tools", serde_json::Map::new(), None, window, cx)).flatten();
    d.frames(500, cx).await;
    let view = screen.and_then(|id| d.read(cx, |ws, _| ws.agent_tools_view(&id)));
    d.ok("Applets → Agent tools opens the developer screen", view.is_some(), "no screen");
    if let Some(view) = view {
        d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
        d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.select_for_test("search_vault", r#"{ "query": "seed" }"#, window, cx)));
        d.frames(200, cx).await;
        d.shot("screen", None, cx).await;
        cx.update(|cx| view.update(cx, |v, cx| v.run_selected(cx)));
        let answered = d.until(5000, cx, |cx| cx.update(|cx| view.read(cx).answer_for_test().is_some())).await.is_some();
        let answer = cx.update(|cx| view.read(cx).answer_for_test());
        d.ok(
            "its runner calls a tool through the host and shows the answer",
            answered && answer.as_ref().is_some_and(|(tool, ok, text)| tool == "search_vault" && *ok && text.contains("Seeds")),
            format!("{answer:?}"),
        );
        d.frames(200, cx).await;
        d.shot("screen-ran", None, cx).await;
        cx.update(|cx| view.update(cx, |v, cx| v.show_calls_for_test(cx)));
        d.frames(200, cx).await;
        d.shot("screen-calls", None, cx).await;
    }
    cx.update(|cx| hub_shutdown(&vault, cx));
    d.summary();
}

fn hub_shutdown(vault: &Path, cx: &mut App) {
    if let Some(hub) = crate::chat::hub(vault, cx) {
        hub.update(cx, |hub, _| hub.service.shutdown());
    }
}
