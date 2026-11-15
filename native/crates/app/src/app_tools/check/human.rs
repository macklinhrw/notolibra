//! The agent-tools check's steps after the `human-browser` skill (October
//! 22, 2026): a page that logs its pointer and key events with their times
//! and whether they were trusted shows the pointer travelling before a
//! click, a press held 60–140 ms, typing key by key with gaps after a real
//! click into the field, and two acting calls started together on one tab
//! running one after the other; two pages opened at once on one site load
//! apart. `download_file` against the local server: a file behind a sign-in
//! cookie is refused before the cookie and saved after it (into the
//! attachment folder, the right size and type, opened in the PDF reader),
//! numbered when saved again, a link's file by its ref with the extension
//! its contents call for, and another site's attachment downloaded by the
//! engine; `web_downloads` lists them.

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Logs pointer, key and input events (type, time, trusted, target id,
/// key, x, y) into `body[data-events]`, which the app's world can read.
const HUMAN_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Human page</title></head><body style="margin: 40px">
<p><label for="name">Name</label> <input id="name"></p>
<p><button id="go" style="width: 160px; height: 48px">Go</button></p>
<p><label for="notes">Notes</label><br><textarea id="notes" rows="4" cols="40"></textarea></p>
<script>
const events = [];
const log = (e) => { events.push([e.type, Math.round(performance.now() * 10) / 10, e.isTrusted ? 1 : 0, (e.target && e.target.id) || '', e.key || '', e.clientX || 0, e.clientY || 0]); document.body.dataset.events = JSON.stringify(events); };
for (const type of ['mousemove', 'mousedown', 'mouseup', 'click', 'keydown', 'keyup', 'input']) document.addEventListener(type, log, true);
</script></body></html>"#;

/// Names its title after when its navigation started.
const PACED_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><script>document.title = 'Paced ' + Math.round(performance.timeOrigin);</script></head><body><p>A paced page.</p></body></html>"#;

const SIGNIN_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Signed in</title></head><body>
<p>Welcome back.</p><p><a href="private/paper.pdf">The paper</a> · <a href="private/report">Monthly report</a></p></body></html>"#;

/// A one-page PDF saying `text`.
fn tiny_pdf(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 24 Tf 72 720 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// One logged event: (type, ms, trusted, target id, key, x, y).
type Event = (String, f64, u8, String, String, f64, f64);

/// The events the page at `tab` (its address) logged.
async fn events(d: &Driver, tab: &str, cx: &mut AsyncApp) -> Vec<Event> {
    let asked = d.read(cx, |ws, cx| {
        ws.web_tab(Some(tab), cx)
            .ok()
            .map(|t| t.pane.read(cx).evaluate_in_frame(None, "document.body.dataset.events || '[]'", Duration::from_secs(5), cx))
    });
    let Some(asked) = asked else { return Vec::new() };
    let Ok(json) = asked.await else { return Vec::new() };
    serde_json::from_str::<String>(&json).ok().and_then(|inner| serde_json::from_str(&inner).ok()).unwrap_or_default()
}

/// Starts a call without waiting for it: its answer arrives in the slot.
fn start(vault: &Path, name: &str, args: Value, cx: &mut AsyncApp) -> Rc<RefCell<Option<ToolResult>>> {
    let call = Call { name: name.into(), args: Args::from_value(&args), vault: vault.to_owned(), chat: None };
    let task = cx.update(|cx| super::super::host::run(call, cx));
    let slot = Rc::new(RefCell::new(None));
    let filled = slot.clone();
    cx.spawn(async move |_| *filled.borrow_mut() = Some(task.await)).detach();
    slot
}

/// The navigation start a paced page's title gives.
fn paced_at(text: &str) -> Option<i64> {
    text.split("“Paced ").nth(1)?.split('”').next()?.trim().parse().ok()
}

pub(super) async fn steps(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    let pages = scratch_dir().join("pages");
    for (name, page) in [("human.html", HUMAN_PAGE), ("paced.html", PACED_PAGE), ("signin.html", SIGNIN_PAGE)] {
        let _ = std::fs::write(pages.join(name), page);
    }

    // The pointer travels before a click; the press is held like a finger's.
    let human = page_url("human.html");
    let opened = call_drawn(d, vault, "browse", json!({ "url": human }), None, cx).await;
    let elements = call_drawn(d, vault, "page_elements", json!({ "tab": human }), None, cx).await;
    let (name, go, notes) =
        (element_ref(&elements.text, "“Name”"), element_ref(&elements.text, "“Go”"), element_ref(&elements.text, "“Notes”"));
    let clicked = call_drawn(d, vault, "click_on_page", json!({ "tab": human, "ref": go.unwrap_or(0) }), None, cx).await;
    let log = events(d, &human, cx).await;
    let down = log.iter().position(|e| e.0 == "mousedown" && e.3 == "go");
    let moves = down.map(|i| log[..i].iter().filter(|e| e.0 == "mousemove" && e.2 == 1).count()).unwrap_or(0);
    let travel = down.and_then(|i| log[..i].iter().find(|e| e.0 == "mousemove").map(|m| log[i].1 - m.1));
    let held = down.and_then(|i| log[i..].iter().find(|e| e.0 == "mouseup").map(|up| up.1 - log[i].1));
    let trusted = log.iter().any(|e| e.0 == "click" && e.3 == "go" && e.2 == 1);
    d.ok(
        "a real click: trusted pointer moves travel to the button first, then a press held 60–140 ms",
        opened.success
            && clicked.success
            && clicked.text.contains("a real click")
            && moves >= 3
            && travel.is_some_and(|t| t >= 100.)
            && held.is_some_and(|h| (45. ..=250.).contains(&h))
            && trusted,
        format!("{} / {moves} moves over {travel:?} ms, held {held:?} ms, trusted click {trusted}", clicked.text),
    );

    // Typing: a real click into the field, then trusted keys a person's gap apart.
    let typed = call_drawn(d, vault, "type_on_page", json!({ "tab": human, "ref": name.unwrap_or(0), "text": "Ann Lee" }), None, cx).await;
    let log = events(d, &human, cx).await;
    let keys: Vec<&Event> = log.iter().filter(|e| e.0 == "keydown" && e.3 == "name").collect();
    let gaps: Vec<f64> = keys.windows(2).map(|w| w[1].1 - w[0].1).collect();
    let mean = if gaps.is_empty() { 0. } else { gaps.iter().sum::<f64>() / gaps.len() as f64 };
    let inputs = log.iter().filter(|e| e.0 == "input" && e.3 == "name" && e.2 == 1).count();
    let pressed_first = matches!((log.iter().position(|e| e.0 == "mousedown" && e.3 == "name"), log.iter().position(|e| e.0 == "keydown" && e.3 == "name")), (Some(press), Some(key)) if press < key);
    d.ok(
        "type_on_page clicks into the field, then types key by key: trusted keydowns 40–100 ms apart",
        typed.success
            && typed.text.contains("typed key by key")
            && typed.text.contains("“Ann Lee”")
            && keys.len() == 7
            && keys.iter().all(|k| k.2 == 1)
            && inputs == 7
            && pressed_first
            && (35. ..=140.).contains(&mean)
            && gaps.iter().all(|g| *g >= 10.),
        format!("{} / {} keys, {inputs} inputs, gaps {gaps:?}, clicked first {pressed_first}", typed.text, keys.len()),
    );

    // One pair of hands: typing and a click started together on one tab
    // run one after the other, in the order they came.
    let before = events(d, &human, cx).await.len();
    let typing = start(vault, "type_on_page", json!({ "tab": human, "ref": notes.unwrap_or(0), "text": "first words" }), cx);
    let clicking = start(vault, "click_on_page", json!({ "tab": human, "ref": go.unwrap_or(0) }), cx);
    d.until(40_000, cx, |_| typing.borrow().is_some() && clicking.borrow().is_some()).await;
    let (typing, clicking) = (
        typing.borrow_mut().take().unwrap_or_else(|| ToolResult::failed("timed out")),
        clicking.borrow_mut().take().unwrap_or_else(|| ToolResult::failed("timed out")),
    );
    let log = events(d, &human, cx).await;
    let new = &log[before.min(log.len())..];
    let last_input = new.iter().rposition(|e| e.0 == "input" && e.3 == "notes");
    let first_press = new.iter().position(|e| e.0 == "mousedown" && e.3 == "go");
    let moves_after = match (last_input, first_press) {
        (Some(input), Some(press)) if input < press => new[input..press].iter().filter(|e| e.0 == "mousemove").count(),
        _ => 0,
    };
    d.ok(
        "two acting calls started together on one tab run in order: all the typing, then the click's pointer and press",
        typing.success && clicking.success && moves_after >= 3,
        format!("{} / {} / last input {last_input:?}, press {first_press:?}, moves between {moves_after}", typing.text, clicking.text),
    );

    // Pacing: two pages on one site opened at once load apart.
    let first = start(vault, "browse", json!({ "url": page_url("paced.html?1") }), cx);
    let second = start(vault, "browse", json!({ "url": page_url("paced.html?2") }), cx);
    d.until(40_000, cx, |_| first.borrow().is_some() && second.borrow().is_some()).await;
    let texts = (
        first.borrow().as_ref().map(|r| r.text.clone()).unwrap_or_default(),
        second.borrow().as_ref().map(|r| r.text.clone()).unwrap_or_default(),
    );
    let apart = paced_at(&texts.0).zip(paced_at(&texts.1)).map(|(a, b)| (a - b).abs());
    d.ok(
        "two pages on one site opened at once load at least a pacing gap apart",
        apart.is_some_and(|ms| ms >= 200),
        format!("{apart:?} ms apart: {} / {}", texts.0, texts.1),
    );

    // Downloads, with the browser's session.
    let _ = std::fs::create_dir_all(vault.join(".obsidian"));
    let _ = std::fs::write(vault.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"Attachments"}"#);
    let (paper, report) = (tiny_pdf("The signed-in paper"), tiny_pdf("The monthly report"));
    let _ = std::fs::create_dir_all(pages.join("private"));
    let _ = std::fs::create_dir_all(pages.join("attach"));
    let _ = std::fs::write(pages.join("private/paper.pdf"), &paper);
    let _ = std::fs::write(pages.join("private/report"), &report);
    let _ = std::fs::write(pages.join("attach/data.csv"), "a,b\n1,2\n");
    let refused = call_drawn(d, vault, "download_file", json!({ "tab": human, "url": "private/paper.pdf" }), None, cx).await;
    d.ok(
        "before signing in the site refuses the file, and nothing is saved",
        !refused.success && refused.text.contains("HTTP 403") && !vault.join("Attachments/paper.pdf").exists(),
        &refused.text,
    );
    let signin = page_url("signin.html");
    let signed = call_drawn(d, vault, "browse", json!({ "url": signin }), None, cx).await;
    let saved = call_drawn(d, vault, "download_file", json!({ "tab": signin, "url": "private/paper.pdf", "open": true }), None, cx).await;
    d.frames(500, cx).await;
    let shown = d.read(cx, |ws, _| {
        ws.ordered_panes()
            .into_iter()
            .any(|id| ws.pane(&id).is_some_and(|p| p.kind == "pdf" && p.resource.as_deref() == Some("Attachments/paper.pdf")))
    });
    d.ok(
        "download_file fetches a file behind the sign-in cookie into the attachment folder and opens it in the PDF reader",
        signed.success
            && saved.success
            && std::fs::read(vault.join("Attachments/paper.pdf")).is_ok_and(|b| b == paper)
            && saved.text.contains("Attachments/paper.pdf")
            && saved.text.contains("PDF")
            && saved.text.contains("untrusted")
            && shown,
        format!("{} / shown {shown}", saved.text),
    );
    let again = call_drawn(d, vault, "download_file", json!({ "tab": signin, "url": page_url("private/paper.pdf") }), None, cx).await;
    d.ok(
        "downloading it again numbers the name rather than replacing the file",
        again.success
            && again.text.contains("Attachments/paper 1.pdf")
            && std::fs::read(vault.join("Attachments/paper 1.pdf")).is_ok_and(|b| b == paper),
        &again.text,
    );
    let elements = call_drawn(d, vault, "page_elements", json!({ "tab": signin }), None, cx).await;
    let link = element_ref(&elements.text, "“Monthly report”");
    let by_ref =
        call_drawn(d, vault, "download_file", json!({ "tab": signin, "ref": link.unwrap_or(0), "folder": "Reports" }), None, cx).await;
    d.ok(
        "download_file takes a link's ref, and gives a file without an extension the one its contents call for",
        by_ref.success
            && std::fs::read(vault.join("Reports/report.pdf")).is_ok_and(|b| b == report)
            && by_ref.text.contains("extension was set"),
        &by_ref.text,
    );
    let port = PORT.get().copied().unwrap_or(0);
    let other = call_drawn(
        d,
        vault,
        "download_file",
        json!({ "tab": signin, "url": format!("http://localhost:{port}/attach/data.csv"), "folder": "Data" }),
        None,
        cx,
    )
    .await;
    d.ok(
        "another site's file, which the page may not fetch, is downloaded by the browser into the vault",
        other.success
            && other.text.contains("by the browser")
            && std::fs::read_to_string(vault.join("Data/data.csv")).is_ok_and(|t| t == "a,b\n1,2\n"),
        &other.text,
    );
    let listed = call_drawn(d, vault, "web_downloads", json!({}), None, cx).await;
    d.ok(
        "web_downloads lists the files with their places in the vault",
        listed.success && listed.text.contains("paper 1.pdf") && listed.text.contains("Data/data.csv"),
        &listed.text,
    );
}
