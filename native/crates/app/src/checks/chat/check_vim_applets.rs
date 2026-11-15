//! Stage 3b of Vim mode (docs/keymaps.md → Applets in Vim mode), after the
//! layer's steps in `NOTOLIBRA_CHAT_TEST=vim`, through real key events:
//!
//! - the chat timeline: a second Escape leaves the composer, `]m` `[m` move
//!   between messages, `yy` copies one, `i` goes back to the composer, and
//!   `k` on the composer's first line comes back up, where `j` `k` scroll;
//! - ⌃W = equalizes two panes that a resize made unequal;
//! - Files: `j` `k` move the cursor, Enter opens a note;
//! - a PDF: `J` and `K` turn pages;
//! - the terminal: typed keys are the shell's, ⌃\ ⌃N enters
//!   terminal-normal (`k` moves its cursor, the badge says NORMAL), `i`
//!   goes back and typing reaches the shell again; ⌃Space opens the
//!   leader from the shell;
//! - a web page (local files): `f` shows hints and typing one follows the
//!   link, `H` goes back, `gi` focuses the field so typed keys go into it,
//!   Esc returns to normal (and `j` then scrolls rather than types), `i`
//!   passes `f` to the page until Esc, and Esc with nothing pending reaches
//!   the page;
//! - and, once Vim mode is off ([`regular_steps`]), `f` on the page shows
//!   no hints and ⌃\ ⌃N leaves the terminal typing.
//!
//! The rest of §5 (November 3, 2026; [`more_steps`]), each setting up its
//! own state: the chat's ⌃C Stop from the composer's normal mode and the
//! timeline, and `Space e q`; Files' `v` and `o` opening splits; a PDF's
//! *N*`G`, ⌥⌘G, ⇥, `v` `e` `y` and `f` on a link; an EPUB's `zi` `z0`,
//! `/` find, `H` back and *N*`G`; the Tasks cursor (`j`, `x`); the graph's
//! `f`; terminal-normal's `w` `e` `b`; and on pages `ym`, hints in an
//! iframe, `yf`, `]]`, `gu`, `R`, `P` and `Space e m`; in regular mode,
//! ⌘← on a page, which a focused field keeps.

use crate::checks::chat::check::vim::*;
use crate::checks::code::check::{ALT, CMD};
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

/// A page's text the app's scripts read (the DOM is shared; page globals
/// aren't, so the page writes what it saw into `data-` attributes).
async fn page_eval(browser: &Entity<crate::browser_pane::BrowserPane>, script: &str, cx: &mut AsyncApp) -> String {
    let task = cx.update(|cx| browser.read(cx).evaluate(script, std::time::Duration::from_secs(3), cx));
    task.await.unwrap_or_else(|e| format!("error: {e}"))
}

/// What the page recorded of the keys it saw (`write_pages`).
const KEYS_SEEN: &str = "document.body.dataset.keys || '{}'";

/// The keys the page recorded (`write_pages`), from `evaluate`'s JSON.
fn keys_seen(raw: &str) -> serde_json::Value {
    let text: String = serde_json::from_str(raw).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn page_url(browser: &Entity<crate::browser_pane::BrowserPane>, cx: &mut AsyncApp) -> String {
    cx.update(|cx| browser.read(cx).page_state().lock().unwrap().url.clone())
}

fn page_mode(browser: &Entity<crate::browser_pane::BrowserPane>, cx: &mut AsyncApp) -> crate::browser_pane::PageMode {
    cx.update(|cx| browser.read(cx).page_mode())
}

pub(super) async fn applet_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    timeline_steps(r, pane, cx).await;
    equalize_steps(r, cx).await;
    files_steps(r, cx).await;
    pdf_steps(r, cx).await;
    terminal_steps(r, cx).await;
    hover_steps(r, pane, cx).await;
    composer_pane_key_steps(r, pane, cx).await;
    mention_scroll_steps(r, pane, cx).await;
    page_steps(r, cx).await;
    more_steps(r, pane, cx).await;
}

/// The features stage 3b left for later (docs/keymaps.md → Applets in Vim
/// mode), each step setting up its own focus and state.
async fn more_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    chat_stop_steps(r, pane, cx).await;
    files_split_steps(r, cx).await;
    pdf_more_steps(r, cx).await;
    epub_steps(r, cx).await;
    tasks_steps(r, cx).await;
    graph_steps(r, cx).await;
    terminal_word_steps(r, cx).await;
    page_more_steps(r, cx).await;
}

fn busy(r: &Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) -> bool {
    r.record(pane, cx).is_some_and(|t| t.meta.status.busy())
}

async fn chat_stop_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let pane_focus = cx.update(|cx| pane.read(cx).focus_handle.clone());
    let composer = cx.update(|cx| pane.read(cx).composer.clone());
    // A long reply (the fake's SLOW), and a message queued behind it.
    r.focus(pane, cx);
    esc(r, cx).await;
    r.focus(pane, cx);
    composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
    typed(r, "iSLOW\n", cx).await;
    r.d.until(5000, cx, |cx| busy(r, pane, cx)).await;
    typed(r, "Queued in vim\n", cx).await;
    r.d.until(2000, cx, |cx| r.record(pane, cx).is_some_and(|t| !t.meta.queued.is_empty())).await;
    let queued = r.record(pane, cx).map(|t| t.meta.queued.len()).unwrap_or(0);
    // `Space e q` from the composer's normal mode: back to edit.
    esc(r, cx).await;
    space(r, cx).await;
    typed(r, "eq", cx).await;
    r.d.frames(200, cx).await;
    let text = r.composer_text(pane, cx);
    let left = r.record(pane, cx).map(|t| t.meta.queued.len()).unwrap_or(0);
    r.d.ok(
        "chat: `Space e q` takes the queued message back to the composer",
        queued == 1 && left == 0 && text.trim() == "Queued in vim",
        format!("queued {queued} → {left}; composer {text:?}"),
    );
    composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
    // ⌃C in the composer's normal mode stops the reply.
    r.focus(pane, cx);
    let running = busy(r, pane, cx);
    ctrl(r, 'c', cx).await;
    let stopped = r.d.until(5000, cx, |cx| !busy(r, pane, cx)).await.is_some();
    r.d.ok("chat: ⌃C in the composer's normal mode stops the reply", running && stopped, format!("running {running} stopped {stopped}"));
    // ⌃C from the timeline.
    r.focus(pane, cx);
    esc(r, cx).await;
    r.focus(pane, cx);
    composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
    typed(r, "iSLOW\n", cx).await;
    r.d.until(5000, cx, |cx| busy(r, pane, cx)).await;
    let running = busy(r, pane, cx);
    esc(r, cx).await;
    esc(r, cx).await;
    let on_timeline = focused(r, &pane_focus, cx);
    ctrl(r, 'c', cx).await;
    let stopped = r.d.until(5000, cx, |cx| !busy(r, pane, cx)).await.is_some();
    r.d.ok(
        "chat: ⌃C on the timeline stops the reply",
        running && on_timeline && stopped,
        format!("running {running} timeline {on_timeline} stopped {stopped}"),
    );
    // Whatever the stop handed back stays out of later steps.
    composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
}

async fn files_split_steps(r: &mut Run, cx: &mut AsyncApp) {
    let saved = r.d.read(cx, |ws, _| ws.layout_for_test());
    let note = r.vault.join("Welcome.md");
    r.d.act(cx, |ws, window, cx| ws.reset_layout(window, cx));
    r.d.act(cx, |ws, window, cx| {
        ws.open_note(&note, None, LinkOptions { keep: true, background: false, side: false }, None, false, window, cx)
    });
    r.d.act(cx, |ws, window, cx| ws.open_files(window, cx));
    r.d.frames(400, cx).await;
    let Some(explorer) = r.d.read(cx, |ws, _| ws.first_files()) else {
        r.d.ok("files: `v` and `o` open in splits", false, "no Files pane");
        return;
    };
    let files_focus = cx.update(|cx| explorer.read(cx).focus_handle(cx));
    for (key, what) in [("v", "right"), ("o", "below")] {
        focus(r, &files_focus, cx);
        r.d.frames(300, cx).await;
        typed(r, "G", cx).await;
        let file = cx.update(|cx| explorer.read(cx).cursor_for_test());
        let before = groups(r, cx);
        typed(r, key, cx).await;
        r.d.frames(400, cx).await;
        let after = groups(r, cx);
        let opened = r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path()));
        let want = file.as_ref().map(|f| r.vault.join(f));
        r.d.ok(
            &format!("files: `{key}` opens the file in a new split {what}"),
            file.as_deref().is_some_and(|f| f.ends_with(".md")) && after == before + 1 && opened == want,
            format!("{file:?}: groups {before} → {after}, active {opened:?}"),
        );
    }
    r.d.act(cx, |ws, window, cx| ws.restore_layout_for_test(saved, window, cx));
    r.d.frames(200, cx).await;
}

async fn pdf_more_steps(r: &mut Run, cx: &mut AsyncApp) {
    let open = |r: &Run, name: &str, links: bool, cx: &mut AsyncApp| {
        let _ = std::fs::write(r.vault.join(name), crate::checks::pdf::check::fixture(links));
        let id =
            r.d.act(cx, |ws, window, cx| {
                ws.open_pdf(name, None, LinkOptions { keep: true, background: false, side: false }, None, false, window, cx)
            })
            .flatten();
        id.and_then(|id| r.d.read(cx, |ws, _| ws.pdf(&id)))
    };
    // A file of its own: the first PDF steps' `Vim.pdf` is open already.
    let Some(pdf) = open(r, "VimKeys.pdf", false, cx) else {
        r.d.ok("pdf: the PDF opens", false, "none");
        return;
    };
    r.d.until(6000, cx, |cx| cx.update(|cx| pdf.read(cx).is_ready() && pdf.read(cx).page_count() == 3)).await;
    let pdf_focus = cx.update(|cx| pdf.read(cx).focus_handle().clone());
    focus(r, &pdf_focus, cx);
    r.d.frames(300, cx).await;
    typed(r, "3G", cx).await;
    r.d.frames(300, cx).await;
    let third = cx.update(|cx| pdf.read(cx).page());
    typed(r, "2gg", cx).await;
    r.d.frames(300, cx).await;
    let second = cx.update(|cx| pdf.read(cx).page());
    typed(r, "G", cx).await;
    r.d.frames(300, cx).await;
    let end = cx.update(|cx| pdf.read(cx).page());
    // `G` alone scrolls to the end, where the last two pages may share the view.
    r.d.ok(
        "pdf: `3G` and `2gg` go to pages 3 and 2; `G` alone to the end",
        third == 3 && second == 2 && end >= 2,
        format!("3G {third}, 2gg {second}, G {end}"),
    );
    // ⌥⌘G: Go to page's field.
    focus(r, &pdf_focus, cx);
    let (g, _) = crate::checks::code::check::key_code('g').unwrap();
    r.d.key(g, "g", CMD | ALT);
    r.d.frames(200, cx).await;
    let entry = cx.update(|cx| pdf.read(cx).page_entry_open());
    esc(r, cx).await;
    r.d.ok("pdf: ⌥⌘G opens Go to page", entry, format!("entry {entry}"));
    // ⇥: the outline, and back.
    focus(r, &pdf_focus, cx);
    r.d.key(48, "\t", 0);
    r.d.frames(200, cx).await;
    let shown = cx.update(|cx| pdf.read(cx).outline_shown_for_test());
    focus(r, &pdf_focus, cx);
    r.d.key(48, "\t", 0);
    r.d.frames(200, cx).await;
    let hidden = !cx.update(|cx| pdf.read(cx).outline_shown_for_test());
    r.d.ok("pdf: ⇥ shows the outline and hides it again", shown && hidden, format!("shown {shown} hidden {hidden}"));
    // `v`: visual mode from the text at the top; `e` a word; `y` copies.
    focus(r, &pdf_focus, cx);
    typed(r, "gg", cx).await;
    r.d.until(3000, cx, |cx| cx.update(|cx| pdf.read(cx).has_text(0))).await;
    r.d.frames(200, cx).await;
    typed(r, "v", cx).await;
    let visual = cx.update(|cx| pdf.read(cx).in_visual());
    typed(r, "e", cx).await;
    let selected = cx.update(|cx| pdf.read(cx).selected_text());
    let copies = crate::app_clipboard::test_copied().len();
    typed(r, "y", cx).await;
    let copied = crate::app_clipboard::test_copied();
    let text = copied.last().and_then(|c| c.text()).unwrap_or_default();
    let left = !cx.update(|cx| pdf.read(cx).in_visual());
    r.d.ok(
        "pdf: `v` `e` selects a word of the text layer; `y` copies it and leaves",
        visual && !selected.is_empty() && copied.len() == copies + 1 && text == selected && left,
        format!("visual {visual} selected {selected:?} copied {text:?} left {left}"),
    );
    // `f`: hints on the links; typing one follows it (page 1's first link goes to page 3).
    let Some(linked) = open(r, "VimLinks.pdf", true, cx) else {
        r.d.ok("pdf: the linked PDF opens", false, "none");
        return;
    };
    r.d.until(6000, cx, |cx| cx.update(|cx| linked.read(cx).is_ready() && linked.read(cx).has_links(0))).await;
    let linked_focus = cx.update(|cx| linked.read(cx).focus_handle().clone());
    focus(r, &linked_focus, cx);
    r.d.frames(300, cx).await;
    typed(r, "f", cx).await;
    let hints = cx.update(|cx| linked.read(cx).hints_for_test()).unwrap_or_default();
    r.d.shot("vim-pdf-hints", None, cx).await;
    if let Some(label) = hints.first() {
        typed(r, label, cx).await;
    }
    r.d.until(2000, cx, |cx| cx.update(|cx| linked.read(cx).page()) >= 2).await;
    let page = cx.update(|cx| linked.read(cx).page());
    // The link's destination is page 3's top, which the view's end may hold below page 2.
    r.d.ok(
        "pdf: `f` hints the links in view; typing one follows it",
        hints.len() == 2 && page >= 2,
        format!("hints {hints:?} page {page}"),
    );
}

async fn epub_steps(r: &mut Run, cx: &mut AsyncApp) {
    let path = r.vault.join("Vim.epub");
    let _ = epub_engine::fixture::write(&path);
    let id =
        r.d.act(cx, |ws, window, cx| {
            ws.open_note(&path, None, LinkOptions { keep: true, background: false, side: false }, None, false, window, cx)
        })
        .flatten();
    let Some(book) = id.and_then(|id| r.d.read(cx, |ws, _| ws.epub(&id))) else {
        r.d.ok("epub: the book opens", false, "none");
        return;
    };
    r.d.until(10000, cx, |cx| cx.update(|cx| book.read(cx).is_ready())).await;
    let book_focus = cx.update(|cx| book.read(cx).focus_handle());
    let place = |cx: &mut AsyncApp| cx.update(|cx| book.read(cx).current().map(|s| (s.place.section, s.place.spread)));
    focus(r, &book_focus, cx);
    r.d.frames(300, cx).await;
    // Zoom: `zi` one step larger, `z0` back to the default.
    let size = cx.update(|cx| book.read(cx).text_size_for_test());
    typed(r, "zi", cx).await;
    let larger = cx.update(|cx| book.read(cx).text_size_for_test());
    typed(r, "z0", cx).await;
    let reset = cx.update(|cx| book.read(cx).text_size_for_test());
    r.d.ok(
        "epub: `zi` makes the text larger, `z0` the default size",
        larger == size + 1 && reset == epub::preferences::ReaderPreferences::default().size,
        format!("{size} → {larger} → {reset}"),
    );
    r.d.until(6000, cx, |cx| cx.update(|cx| book.read(cx).is_ready())).await;
    r.d.frames(400, cx).await;
    // `gg`, then `/` finds a passage in the third chapter and turns to it.
    focus(r, &book_focus, cx);
    typed(r, "gg", cx).await;
    r.d.until(3000, cx, |cx| place(cx).is_some_and(|p| p == (0, 0))).await;
    let start = place(cx);
    typed(r, "/", cx).await;
    let field = cx.update(|cx| book.read(cx).find_field_for_test());
    let in_field = field.as_ref().is_some_and(|f| focused(r, &cx.update(|cx| f.read(cx).state.read(cx).focus_handle(cx)), cx));
    typed(r, "Chapter 3 begins", cx).await;
    enter(r, cx).await;
    r.d.until(10000, cx, |cx| place(cx).is_some_and(|p| p.0 == 2)).await;
    let found = cx.update(|cx| book.read(cx).find_for_test());
    let there = place(cx);
    r.d.shot("vim-epub-find", None, cx).await;
    r.d.ok(
        "epub: `/` finds a passage in the book and turns to it",
        start == Some((0, 0))
            && in_field
            && found.is_some_and(|(hits, current, _)| hits == 1 && current == Some(0))
            && there.is_some_and(|p| p.0 == 2),
        format!("start {start:?} field {in_field} found {found:?} at {there:?}"),
    );
    esc(r, cx).await;
    // `H`: back to where the find left from.
    focus(r, &book_focus, cx);
    let history = cx.update(|cx| book.read(cx).history_for_test());
    typed(r, "H", cx).await;
    r.d.until(5000, cx, |cx| place(cx).is_some_and(|p| p.0 == 0)).await;
    let back = place(cx);
    r.d.ok(
        "epub: `H` goes back to where the jump left from",
        history.0 >= 1 && back == Some((0, 0)),
        format!("history {history:?} back at {back:?}"),
    );
    // `3G`: the chapter's third page.
    focus(r, &book_focus, cx);
    typed(r, "3G", cx).await;
    r.d.until(5000, cx, |cx| place(cx).is_some_and(|p| p.1 == 2)).await;
    let info = cx.update(|cx| book.read(cx).current().map(|s| (s.place.section, s.info.page, s.info.pages)));
    r.d.ok(
        "epub: `3G` turns to page 3 of the chapter",
        info.is_some_and(|(section, page, pages)| section == 0 && (page == 3 || (pages < 3 && page == pages))),
        format!("{info:?}"),
    );
}

async fn tasks_steps(r: &mut Run, cx: &mut AsyncApp) {
    let _ = std::fs::create_dir_all(r.vault.join("Tasks"));
    let _ = std::fs::write(r.vault.join("Tasks/Vim.md"), "# Vim\n\n- [ ] Vim task one\n- [ ] Vim task two\n");
    let mut state = serde_json::Map::new();
    state.insert("view".into(), serde_json::Value::String("project".into()));
    state.insert("project".into(), serde_json::Value::String("Tasks/Vim.md".into()));
    let id = r.d.act(cx, |ws, window, cx| ws.open_tool("tasks", state, None, window, cx)).flatten();
    let pane = id.and_then(|id| r.d.read(cx, |ws, _| ws.organize_view(&id))).and_then(|view| match view {
        crate::organize::OrganizeView::Tasks(pane) => Some(pane),
        _ => None,
    });
    let Some(tasks) = pane else {
        r.d.ok("tasks: the Tasks pane", false, "none");
        return;
    };
    let tasks_focus = cx.update(|cx| tasks.read(cx).focus_handle.clone());
    // The index finds the new note.
    let mut cursor = None;
    for _ in 0..20 {
        focus(r, &tasks_focus, cx);
        typed(r, "j", cx).await;
        cursor = cx.update(|cx| tasks.read(cx).cursor_for_test());
        if cursor.is_some() {
            break;
        }
        r.d.frames(300, cx).await;
    }
    let Some((title, done)) = cursor else {
        r.d.skip("tasks: `j` `k` move the cursor; `x` completes the task", "the project's tasks never listed");
        return;
    };
    typed(r, "j", cx).await;
    let second = cx.update(|cx| tasks.read(cx).cursor_for_test());
    typed(r, "k", cx).await;
    let first = cx.update(|cx| tasks.read(cx).cursor_for_test());
    typed(r, "x", cx).await;
    r.d.until(3000, cx, |cx| {
        cx.update(|cx| tasks.read(cx).cursor_for_test()).is_none_or(|(_, d)| d)
            || std::fs::read_to_string(r.vault.join("Tasks/Vim.md")).is_ok_and(|t| t.contains("- [x] Vim task one"))
    })
    .await;
    let file = std::fs::read_to_string(r.vault.join("Tasks/Vim.md")).unwrap_or_default();
    r.d.shot("vim-tasks-cursor", None, cx).await;
    r.d.ok(
        "tasks: `j` `k` move the task cursor; `x` completes the task",
        title == "Vim task one"
            && !done
            && second.as_ref().is_some_and(|(t, _)| t == "Vim task two")
            && first.as_ref().is_some_and(|(t, _)| t == "Vim task one")
            && file.contains("- [x] Vim task one"),
        format!("{title:?} → {second:?} → {first:?}; file {file:?}"),
    );
}

async fn graph_steps(r: &mut Run, cx: &mut AsyncApp) {
    let id = r.d.act(cx, |ws, window, cx| ws.open_tool("graph", serde_json::Map::new(), None, window, cx)).flatten();
    let graph = id.and_then(|id| {
        r.d.read(cx, |ws, _| match ws.tool(&id) {
            Some(crate::tools::ToolView::Graph(view)) => Some(view),
            _ => None,
        })
    });
    let Some(graph) = graph else {
        r.d.ok("graph: the vault graph opens", false, "none");
        return;
    };
    let stage = cx.update(|cx| graph.read(cx).stage.clone());
    r.d.until(10000, cx, |cx| cx.update(|cx| stage.read(cx).node_on_view(0).is_some())).await;
    r.d.frames(800, cx).await;
    let stage_focus = cx.update(|cx| stage.read(cx).focus_handle.clone());
    focus(r, &stage_focus, cx);
    r.d.frames(100, cx).await;
    typed(r, "f", cx).await;
    let hints = cx.update(|cx| stage.read(cx).hints_for_test()).unwrap_or_default();
    r.d.shot("vim-graph-hints", None, cx).await;
    if let Some(label) = hints.first() {
        typed(r, label, cx).await;
    }
    r.d.until(3000, cx, |cx| r.d.active(cx).1 == "note").await;
    let (_, kind, _) = r.d.active(cx);
    r.d.ok(
        "graph: `f` hints the nodes in view; typing one opens its note",
        !hints.is_empty() && kind == "note",
        format!("{} hints, then {kind}", hints.len()),
    );
}

async fn terminal_word_steps(r: &mut Run, cx: &mut AsyncApp) {
    let id = r.d.act(cx, |ws, window, cx| ws.new_terminal(None, window, cx));
    let Some(terminal) = id.and_then(|id| r.d.read(cx, |ws, _| ws.terminal(&id))) else {
        r.d.ok("terminal: a terminal", false, "none");
        return;
    };
    r.d.until(6000, cx, |cx| cx.update(|cx| terminal.read(cx).terminal().is_some_and(|t| t.pid().is_some()))).await;
    let term_focus = cx.update(|cx| terminal.read(cx).focus_handle.clone());
    focus(r, &term_focus, cx);
    r.d.frames(800, cx).await;
    typed(r, "echo alpha-beta gamma\n", cx).await;
    r.d.frames(500, cx).await;
    let (backslash, _) = crate::checks::code::check::key_code('\\').unwrap();
    r.d.key(backslash, "\\", CTRL);
    ctrl(r, 'n', cx).await;
    let rows = |cx: &mut AsyncApp| cx.update(|cx| terminal.read(cx).terminal().map(|t| t.row_text()).unwrap_or_default());
    // To the output row (Vim's *N*`G`), its start.
    let output = rows(cx).iter().rposition(|row| row.starts_with("alpha-beta"));
    typed(r, &format!("{}G0", output.map_or(1, |row| row + 1)), cx).await;
    let cursor = |cx: &mut AsyncApp| cx.update(|cx| terminal.read(cx).normal_cursor_for_test());
    let Some(start) = cursor(cx) else {
        r.d.ok("terminal: `w` `e` `b` move by words", false, "not in terminal-normal");
        return;
    };
    let text = rows(cx);
    let want_w = crate::terminal::word_motion(&text, start, crate::terminal::Word::Next, false, 1);
    typed(r, "w", cx).await;
    let w = cursor(cx);
    let want_e = crate::terminal::word_motion(&text, want_w, crate::terminal::Word::End, false, 1);
    typed(r, "e", cx).await;
    let e = cursor(cx);
    let want_big = crate::terminal::word_motion(&text, start, crate::terminal::Word::Next, true, 1);
    typed(r, "0W", cx).await;
    let big = cursor(cx);
    typed(r, "b", cx).await;
    let b = cursor(cx);
    let row = text.get(start.1 as usize).cloned().unwrap_or_default();
    r.d.ok(
        "terminal-normal: `w` `e` `W` `b` move by words",
        row.starts_with("alpha-beta")
            && w == Some(want_w)
            && want_w == (5, start.1)
            && e == Some(want_e)
            && big == Some(want_big)
            && want_big == (11, start.1)
            && b == Some((6, start.1)),
        format!("row {row:?}: {start:?} w {w:?} e {e:?} W {big:?} b {b:?}"),
    );
    typed(r, "i", cx).await;
}

/// A page with a `rel=next` link, a link, and a frame with a link of its own.
fn write_frame_pages(dir: &std::path::Path) -> String {
    let _ = std::fs::write(
        dir.join("frame.html"),
        "<!doctype html><body style='margin:0'><a id=inner href='two.html' style='display:block;margin:20px;font-size:22px'>Frame link</a></body>",
    );
    let three = "<!doctype html><title>Three [x]</title><link rel=next href='two.html'><body style='margin:0'><a id=out href='one.html' style='display:block;margin:30px;font-size:22px'>Out link</a><iframe id=frame src='frame.html' style='margin:30px;width:400px;height:150px;border:1px solid #888'></iframe></body>";
    let _ = std::fs::write(dir.join("three.html"), three);
    format!("file://{}", dir.join("three.html").display())
}

async fn load(r: &Run, browser: &Entity<crate::browser_pane::BrowserPane>, end: &str, cx: &mut AsyncApp) {
    r.d.until(8000, cx, |cx| page_url(browser, cx).ends_with(end) && cx.update(|cx| browser.read(cx).has_loaded_page())).await;
    r.d.frames(400, cx).await;
}

async fn page_more_steps(r: &mut Run, cx: &mut AsyncApp) {
    let dir = crate::checks::chat::check::scratch_dir().join("pages");
    let (one, two) = write_pages(&dir);
    let three = write_frame_pages(&dir);
    r.d.act(cx, |ws, window, cx| ws.open_web(&three, browser_data::Transition::Typed, None, window, cx));
    let id = r.d.read(cx, |ws, _| ws.active_pane());
    let Some(browser) = id.and_then(|id| r.d.read(cx, |ws, _| ws.browser_for_test(&id))) else {
        r.d.ok("page: the frame page opens", false, "none");
        return;
    };
    load(r, &browser, "three.html", cx).await;
    let page_focus = cx.update(|cx| browser.read(cx).page_focus_for_test());
    focus(r, &page_focus, cx);
    r.d.frames(300, cx).await;
    // `ym`: the page as a Markdown link.
    typed(r, "ym", cx).await;
    let copied = crate::app_clipboard::test_copied().last().and_then(|c| c.text()).unwrap_or_default();
    r.d.ok("page: `ym` copies the page as a Markdown link", copied == format!("[Three \\[x\\]]({three})"), copied);
    // `Space e m`: Mark an area, and again to cancel.
    focus(r, &page_focus, cx);
    space(r, cx).await;
    typed(r, "em", cx).await;
    let marking = cx.update(|cx| browser.read(cx).annotating());
    focus(r, &page_focus, cx);
    space(r, cx).await;
    typed(r, "em", cx).await;
    let cancelled = !cx.update(|cx| browser.read(cx).annotating());
    r.d.ok(
        "page: `Space e m` marks an area, and again cancels it",
        marking && cancelled,
        format!("marking {marking} cancelled {cancelled}"),
    );
    // `f`: the frame's link has a hint too; following it loads the frame.
    focus(r, &page_focus, cx);
    typed(r, "f", cx).await;
    r.d.until(3000, cx, |cx| cx.update(|cx| browser.read(cx).hints_for_test().is_some())).await;
    let hints = cx.update(|cx| browser.read(cx).hints_for_test()).unwrap_or_default();
    r.d.shot("vim-page-frame-hints", None, cx).await;
    if let Some(label) = hints.get(1) {
        typed(r, label, cx).await;
    }
    let frame_url = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            browser
                .read(cx)
                .page()
                .map(|p| p.frames().into_iter().filter(|f| !f.main).map(|f| f.url).collect::<Vec<_>>())
                .unwrap_or_default()
        })
    };
    r.d.until(5000, cx, |cx| frame_url(cx).iter().any(|u| u.ends_with("two.html"))).await;
    let frames = frame_url(cx);
    r.d.ok(
        "page: hints cover a frame's links; typing one follows it in the frame",
        hints.len() == 2 && frames.iter().any(|u| u.ends_with("two.html")) && page_url(&browser, cx) == three,
        format!("hints {hints:?} frames {frames:?} page {}", page_url(&browser, cx)),
    );
    // `yf`: a link's address.
    focus(r, &page_focus, cx);
    typed(r, "yf", cx).await;
    r.d.until(3000, cx, |cx| cx.update(|cx| browser.read(cx).hints_for_test().is_some())).await;
    let labels = cx.update(|cx| browser.read(cx).hints_for_test()).unwrap_or_default();
    if let Some(label) = labels.first() {
        typed(r, label, cx).await;
    }
    let copied = crate::app_clipboard::test_copied().last().and_then(|c| c.text()).unwrap_or_default();
    r.d.ok("page: `yf` copies a link by its hint", copied == one, format!("{labels:?} copied {copied}"));
    // `R`: reloads (a mark the app's script set is gone).
    focus(r, &page_focus, cx);
    page_eval(&browser, "document.body.dataset.mark = 'set'", cx).await;
    typed(r, "R", cx).await;
    r.d.frames(1500, cx).await;
    load(r, &browser, "three.html", cx).await;
    let mark = page_eval(&browser, "document.body.dataset.mark || 'gone'", cx).await;
    r.d.ok("page: `R` reloads the page", mark == "\"gone\"", mark);
    load(r, &browser, "three.html", cx).await;
    // `]]`: the `rel=next` page.
    focus(r, &page_focus, cx);
    typed(r, "]]", cx).await;
    load(r, &browser, "two.html", cx).await;
    let next = page_url(&browser, cx);
    r.d.ok("page: `]]` follows the page's next link", next == two, next);
    // `gu`: up one level, the folder.
    focus(r, &page_focus, cx);
    typed(r, "gu", cx).await;
    r.d.until(5000, cx, |cx| page_url(&browser, cx).ends_with("/pages/")).await;
    let up = page_url(&browser, cx);
    r.d.ok("page: `gu` goes up one level of the address", up.ends_with("/pages/"), up);
    // `P`: the copied address in a new tab.
    let tabs = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.browser_for_test(id).is_some()).count());
    crate::app_clipboard::set_test_item(ClipboardItem::new_string(two.clone()));
    focus(r, &page_focus, cx);
    typed(r, "P", cx).await;
    r.d.until(5000, cx, |cx| {
        r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.browser_for_test(id).is_some()).count()) > tabs
    })
    .await;
    let after = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.browser_for_test(id).is_some()).count());
    r.d.ok("page: `P` opens the copied address in a new tab", after == tabs + 1, format!("{tabs} → {after} pages"));
}

async fn timeline_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // Two exchanges, from the fake provider.
    for text in ["first question", "second question"] {
        // Into insert from wherever the composer's mode was left.
        r.focus(pane, cx);
        esc(r, cx).await;
        r.focus(pane, cx);
        typed(r, &format!("i{text}\n"), cx).await;
        let want = if text.starts_with("first") { 2 } else { 4 };
        r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).timeline_for_test().1) >= want).await;
        r.d.frames(300, cx).await;
    }
    let pane_focus = cx.update(|cx| pane.read(cx).focus_handle.clone());
    let composer_focus = cx.update(|cx| pane.read(cx).composer.read(cx).focus_handle(cx));
    let messages = cx.update(|cx| pane.read(cx).timeline_for_test().1);

    // From the composer's normal mode (one line, so on both edges), `G` and
    // `gg` go to the chat's last and first message.
    r.focus(pane, cx);
    esc(r, cx).await;
    typed(r, "G", cx).await;
    r.d.frames(150, cx).await;
    let (last, count) = cx.update(|cx| pane.read(cx).timeline_for_test());
    let g_left = focused(r, &pane_focus, cx);
    typed(r, "gg", cx).await;
    r.d.frames(150, cx).await;
    let (first, _) = cx.update(|cx| pane.read(cx).timeline_for_test());
    let ids = r.record(pane, cx).map(|record| record.messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>()).unwrap_or_default();
    r.d.ok(
        "chat: `G` and `gg` from the composer's normal mode go to the chat's last and first message",
        g_left && count >= 2 && last.as_ref() == ids.last() && first.as_ref() == ids.first(),
        format!(
            "focus on the chat {g_left}; {count} messages; G {last:?} gg {first:?}; ids {} … {}",
            ids.first().cloned().unwrap_or_default(),
            ids.last().cloned().unwrap_or_default()
        ),
    );
    // The composer is in insert after sending: Escape twice leaves it.
    r.focus(pane, cx);
    esc(r, cx).await;
    esc(r, cx).await;
    let left = focused(r, &pane_focus, cx);
    typed(r, "gg", cx).await;
    let first = cx.update(|cx| pane.read(cx).timeline_for_test().0);
    typed(r, "]m", cx).await;
    let second = cx.update(|cx| pane.read(cx).timeline_for_test().0);
    typed(r, "]m[m", cx).await;
    let back = cx.update(|cx| pane.read(cx).timeline_for_test().0);
    r.d.ok(
        "chat timeline: `gg`, `]m` and `[m` move between messages",
        left && messages >= 4 && first.is_some() && second.is_some() && first != second && back == second,
        format!("left {left} {messages} messages, {first:?} → {second:?} → {back:?}"),
    );
    let copies = crate::app_clipboard::test_copied().len();
    typed(r, "yy", cx).await;
    let copied = crate::app_clipboard::test_copied();
    let record = r.record(pane, cx);
    let want = record.and_then(|r| r.messages.iter().find(|m| Some(&m.id) == back.as_ref()).map(|m| m.text.clone()));
    let last = copied.last().and_then(|item| item.text());
    r.d.ok(
        "chat timeline: `yy` copies the message",
        copied.len() == copies + 1 && last.is_some() && last == want,
        format!("{last:?} want {want:?}"),
    );
    r.d.shot("vim-chat-timeline", r.bounds(pane, cx), cx).await;
    let text_before = r.composer_text(pane, cx);
    typed(r, "i", cx).await;
    let composer = focused(r, &composer_focus, cx);
    r.d.ok(
        "chat timeline: `i` focuses the composer, typing nothing",
        composer && r.composer_text(pane, cx) == text_before,
        format!("composer {composer} {:?}", r.composer_text(pane, cx)),
    );

    // From the composer's normal mode, `k` on its first line goes up to
    // the chat, which `j` `k` `d` `u` then scroll.
    esc(r, cx).await;
    typed(r, "k", cx).await;
    let up = focused(r, &pane_focus, cx);
    let (offset, max) = cx.update(|cx| pane.read(cx).timeline_scroll_for_test());
    typed(r, "gg", cx).await;
    r.d.frames(100, cx).await;
    let (top, _) = cx.update(|cx| pane.read(cx).timeline_scroll_for_test());
    typed(r, "j", cx).await;
    r.d.frames(100, cx).await;
    let (down, _) = cx.update(|cx| pane.read(cx).timeline_scroll_for_test());
    typed(r, "k", cx).await;
    r.d.frames(100, cx).await;
    let (again, _) = cx.update(|cx| pane.read(cx).timeline_scroll_for_test());
    let scrolls = max <= 0. || (down > top && again < down);
    r.d.ok(
        "chat timeline: `k` on the composer's first line focuses the chat; `j` `k` scroll it",
        up && scrolls,
        format!("focused {up}; offset {offset} of {max}; gg {top} → j {down} → k {again}"),
    );
}

async fn equalize_steps(r: &mut Run, cx: &mut AsyncApp) {
    let saved = r.d.read(cx, |ws, _| ws.layout_for_test());
    let note = r.vault.join("Welcome.md");
    r.d.act(cx, |ws, window, cx| ws.reset_layout(window, cx));
    r.d.act(cx, |ws, window, cx| {
        ws.open_note(&note, None, LinkOptions { keep: true, background: false, side: false }, None, false, window, cx)
    });
    r.d.frames(200, cx).await;
    let note_pane = r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).map(|n| n.read(app).focus_handle(app)));
    let Some(note_focus) = note_pane else {
        r.d.ok("equalize: a note", false, "none");
        return;
    };
    focus(r, &note_focus, cx);
    space(r, cx).await;
    typed(r, "wv", cx).await;
    r.d.frames(200, cx).await;
    for _ in 0..4 {
        ctrl(r, 'w', cx).await;
        typed(r, ">", cx).await;
    }
    let widths = |r: &Run, cx: &mut AsyncApp| -> Vec<f64> {
        let (active, rects) = r.d.read(cx, |ws, _| (ws.active_group(), pane_layout::geometry::group_rects(&ws.layout_for_test())));
        let active = rects.iter().find(|(id, _)| Some(id) == active.as_ref()).map(|(_, b)| (b.y, b.height));
        // The active group and its neighbours in the same row.
        rects
            .iter()
            .filter(|(_, b)| active.is_some_and(|(y, h)| (b.y - y).abs() < 1. && (b.height - h).abs() < 1.))
            .map(|(_, b)| b.width)
            .collect()
    };
    let before = widths(r, cx);
    ctrl(r, 'w', cx).await;
    typed(r, "=", cx).await;
    r.d.frames(150, cx).await;
    let after = widths(r, cx);
    let spread = |w: &[f64]| w.iter().cloned().fold(f64::MIN, f64::max) - w.iter().cloned().fold(f64::MAX, f64::min);
    r.d.ok(
        "⌃W = equalizes the panes a resize made unequal",
        before.len() >= 2 && spread(&before) > 100. && spread(&after) < 4.,
        format!("{before:?} → {after:?}"),
    );
    r.d.act(cx, |ws, window, cx| ws.restore_layout_for_test(saved, window, cx));
    r.d.frames(150, cx).await;
}

async fn files_steps(r: &mut Run, cx: &mut AsyncApp) {
    r.d.act(cx, |ws, window, cx| ws.open_files(window, cx));
    r.d.frames(300, cx).await;
    let Some(explorer) = r.d.read(cx, |ws, _| ws.first_files()) else {
        r.d.ok("files: the Files pane", false, "none");
        return;
    };
    let files_focus = cx.update(|cx| explorer.read(cx).focus_handle(cx));
    focus(r, &files_focus, cx);
    // Files reveals the active note as it changes; let that settle first.
    r.d.frames(800, cx).await;
    typed(r, "gg", cx).await;
    let top = cx.update(|cx| explorer.read(cx).cursor_for_test());
    typed(r, "jj", cx).await;
    let down = cx.update(|cx| explorer.read(cx).cursor_for_test());
    typed(r, "k", cx).await;
    let up = cx.update(|cx| explorer.read(cx).cursor_for_test());
    let rows = cx.update(|cx| explorer.read(cx).visible_for_test());
    r.d.ok(
        "files: `gg`, `j` and `k` move the cursor",
        top.is_some() && down.is_some() && down != top && up.is_some() && up != down,
        format!("{top:?} → {down:?} → {up:?} in {rows:?}"),
    );
    // Enter on a note opens it.
    typed(r, "G", cx).await;
    let last = cx.update(|cx| explorer.read(cx).cursor_for_test());
    enter(r, cx).await;
    r.d.frames(300, cx).await;
    let opened = r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path()));
    let want = last.as_ref().map(|l| r.vault.join(l));
    r.d.ok(
        "files: `G` then Enter opens the note",
        last.as_deref().is_some_and(|l| l.ends_with(".md")) && opened.is_some() && opened == want,
        format!("{last:?} opened {opened:?}"),
    );
}

async fn pdf_steps(r: &mut Run, cx: &mut AsyncApp) {
    let _ = std::fs::write(r.vault.join("Vim.pdf"), crate::checks::pdf::check::fixture(false));
    let id =
        r.d.act(cx, |ws, window, cx| {
            ws.open_pdf("Vim.pdf", None, LinkOptions { keep: true, background: false, side: false }, None, false, window, cx)
        })
        .flatten();
    let Some(pdf) = id.and_then(|id| r.d.read(cx, |ws, _| ws.pdf(&id))) else {
        r.d.ok("pdf: the PDF opens", false, "none");
        return;
    };
    r.d.until(6000, cx, |cx| cx.update(|cx| pdf.read(cx).is_ready() && pdf.read(cx).page_count() == 3)).await;
    let pdf_focus = cx.update(|cx| pdf.read(cx).focus_handle().clone());
    focus(r, &pdf_focus, cx);
    r.d.frames(300, cx).await;
    let start = cx.update(|cx| pdf.read(cx).page());
    typed(r, "J", cx).await;
    r.d.frames(300, cx).await;
    let next = cx.update(|cx| pdf.read(cx).page());
    typed(r, "K", cx).await;
    r.d.frames(300, cx).await;
    let back = cx.update(|cx| pdf.read(cx).page());
    r.d.ok("pdf: `J` turns to the next page, `K` back", next == start + 1 && back == start, format!("{start} → {next} → {back}"));
}

async fn terminal_steps(r: &mut Run, cx: &mut AsyncApp) {
    let id = r.d.act(cx, |ws, window, cx| ws.new_terminal(None, window, cx));
    let Some(terminal) = id.and_then(|id| r.d.read(cx, |ws, _| ws.terminal(&id))) else {
        r.d.ok("terminal: a terminal", false, "none");
        return;
    };
    r.d.until(6000, cx, |cx| cx.update(|cx| terminal.read(cx).terminal().is_some_and(|t| t.pid().is_some()))).await;
    let term_focus = cx.update(|cx| terminal.read(cx).focus_handle.clone());
    focus(r, &term_focus, cx);
    r.d.frames(800, cx).await;
    let text = |cx: &mut AsyncApp| cx.update(|cx| terminal.read(cx).terminal().map(|t| t.text().join("\n")).unwrap_or_default());
    // Insert: j and k type, Space types, ⌃W goes to the shell.
    typed(r, "echo jk vimtest-one\n", cx).await;
    r.d.until(3000, cx, |cx| text(cx).matches("jk vimtest-one").count() >= 2).await;
    let typed_ok = text(cx).matches("jk vimtest-one").count() >= 2;
    r.d.ok("terminal: in insert, `j`, `k` and Space go to the shell", typed_ok, text(cx).lines().last().unwrap_or_default().to_owned());
    // ⌃\ ⌃N: terminal-normal.
    let (backslash, _) = crate::checks::code::check::key_code('\\').unwrap();
    r.d.key(backslash, "\\", CTRL);
    ctrl(r, 'n', cx).await;
    let normal = cx.update(|cx| terminal.read(cx).in_normal());
    let badge = cx.update(|cx| terminal.read(cx).vim_badge().0);
    let before = text(cx);
    typed(r, "kkx", cx).await;
    let unchanged = text(cx) == before;
    r.d.shot("vim-terminal-normal", None, cx).await;
    r.d.ok(
        "terminal: ⌃\\ ⌃N enters terminal-normal; keys type nothing; the badge says NORMAL",
        normal && badge == "NORMAL" && unchanged,
        format!("normal {normal} badge {badge} unchanged {unchanged}"),
    );
    typed(r, "i", cx).await;
    let insert = !cx.update(|cx| terminal.read(cx).in_normal());
    typed(r, "echo vimtest-two\n", cx).await;
    r.d.until(3000, cx, |cx| text(cx).matches("vimtest-two").count() >= 2).await;
    r.d.ok(
        "terminal: `i` goes back to the shell, which takes typing again",
        insert && text(cx).matches("vimtest-two").count() >= 2,
        format!("insert {insert}"),
    );
    // ⌃Space opens the leader straight from the shell; Esc closes it, and typing reaches the shell again.
    r.d.key(49, " ", CTRL);
    r.d.frames(100, cx).await;
    let leader = r.d.with_window(cx, |window, cx| crate::vim_layer::which_key_for_test(window, cx)).flatten();
    let still_insert = !cx.update(|cx| terminal.read(cx).in_normal());
    r.d.key(53, "\u{1b}", 0);
    r.d.frames(100, cx).await;
    let closed = r.d.with_window(cx, |window, cx| crate::vim_layer::which_key_for_test(window, cx)).flatten().is_none();
    typed(r, "echo vimtest-three\n", cx).await;
    r.d.until(3000, cx, |cx| text(cx).matches("vimtest-three").count() >= 2).await;
    let typing = text(cx).matches("vimtest-three").count() >= 2;
    r.d.ok(
        "terminal: ⌃Space opens the leader from the shell; Esc closes it and the shell takes typing again",
        leader.is_some() && still_insert && closed && typing,
        format!("leader {leader:?}; insert {still_insert}; closed {closed}; typing {typing}"),
    );
    // ⌃Space g v from the shell opens Code.
    let code_panes = |r: &Run, cx: &mut AsyncApp| {
        r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "code")).count())
    };
    let before_code = code_panes(r, cx);
    r.d.key(49, " ", CTRL);
    r.d.frames(100, cx).await;
    typed(r, "gv", cx).await;
    r.d.frames(300, cx).await;
    let after_code = code_panes(r, cx);
    r.d.ok(
        "terminal: ⌃Space g v opens Code",
        after_code > before_code || (before_code > 0 && r.d.active(cx).1 == "code"),
        format!("{before_code} → {after_code} code panes; active {:?}", r.d.active(cx)),
    );
    // Put things back for the next steps: the Code pane closed, the terminal focused.
    if after_code > before_code {
        let (id, kind, _) = r.d.active(cx);
        if kind == "code" {
            r.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
        }
    }
    focus(r, &term_focus, cx);
    r.d.frames(200, cx).await;

    // Leaving the terminal: F6 and ⌥⌘← are the app's, from the shell.
    let groups = r.d.read(cx, |ws, _| ws.visible_group_count());
    focus(r, &term_focus, cx);
    r.d.frames(200, cx).await;
    r.d.key(97, "\u{F709}", 0);
    r.d.frames(300, cx).await;
    let f6_left = !focused(r, &term_focus, cx);
    focus(r, &term_focus, cx);
    r.d.frames(200, cx).await;
    // Whichever side has a neighbour.
    r.d.key(123, "\u{F702}", CMD | ALT);
    r.d.frames(300, cx).await;
    if focused(r, &term_focus, cx) {
        r.d.key(124, "\u{F703}", CMD | ALT);
        r.d.frames(300, cx).await;
    }
    let arrow_left = !focused(r, &term_focus, cx);
    r.d.ok(
        "terminal: F6 and ⌥⌘← leave the terminal",
        groups >= 2 && f6_left && arrow_left,
        format!("{groups} groups; F6 left {f6_left}; ⌥⌘← left {arrow_left}"),
    );

    // ⌃H ⌃L from the shell go to the next pane; in a full-screen program
    // (the alternate screen) they are the program's.
    let ctrl = |r: &Run, ch: char| {
        if let Some((code, _)) = crate::checks::code::check::key_code(ch) {
            r.d.key(code, &ch.to_string(), CTRL);
        }
    };
    focus(r, &term_focus, cx);
    r.d.frames(200, cx).await;
    // Whichever side has a neighbour.
    ctrl(r, 'h');
    r.d.frames(300, cx).await;
    if focused(r, &term_focus, cx) {
        ctrl(r, 'l');
        r.d.frames(300, cx).await;
    }
    let shell_left = !focused(r, &term_focus, cx);
    focus(r, &term_focus, cx);
    typed(r, "printf '\\033[?1049h'\n", cx).await;
    r.d.until(3000, cx, |cx| cx.update(|cx| terminal.read(cx).terminal().is_some_and(|t| t.alt_screen()))).await;
    let alt = cx.update(|cx| terminal.read(cx).terminal().is_some_and(|t| t.alt_screen()));
    ctrl(r, 'h');
    r.d.frames(200, cx).await;
    ctrl(r, 'l');
    r.d.frames(300, cx).await;
    let stayed = focused(r, &term_focus, cx);
    typed(r, "printf '\\033[?1049l'\n", cx).await;
    r.d.frames(300, cx).await;
    r.d.ok(
        "terminal: ⌃H/⌃L from the shell go to the next pane; in a full-screen program they stay in it",
        shell_left && alt && stayed,
        format!("shell left {shell_left}; alt screen {alt}; stayed {stayed}"),
    );
}

/// The `@` menu keeps its highlighted row in view as ↓ moves it past the
/// rows that show (Macklin, November 3, 2026).
async fn mention_scroll_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    for i in 0..14 {
        let _ = std::fs::write(r.vault.join(format!("Mention scroll {i:02}.md")), "x\n");
    }
    // The vault index takes the new notes in.
    r.d.frames(2500, cx).await;
    r.focus(pane, cx);
    esc(r, cx).await;
    r.focus(pane, cx);
    typed(r, "i@scrol", cx).await;
    for _ in 0..10 {
        if cx.update(|cx| pane.read(cx).mention_menu_for_test()).is_some_and(|(n, _, _)| n >= 12) {
            break;
        }
        // The query again, so the menu reads the catalog anew.
        typed(r, "l", cx).await;
        r.d.frames(500, cx).await;
        r.d.key(51, "\u{7f}", 0);
        r.d.frames(300, cx).await;
    }
    let before = cx.update(|cx| pane.read(cx).mention_menu_for_test());
    for _ in 0..11 {
        // ↓ (key code 125).
        r.d.key(125, "\u{F701}", 0);
        r.d.frames(40, cx).await;
    }
    r.d.frames(150, cx).await;
    let after = cx.update(|cx| pane.read(cx).mention_menu_for_test());
    esc(r, cx).await;
    esc(r, cx).await;
    let scrolled = matches!((before, after), (Some((_, _, top)), Some((_, 11, now))) if top <= 0.5 && now > 32.);
    r.d.ok("chat: ↓ in the `@` menu scrolls the list to keep the highlighted row in view", scrolled, format!("{before:?} → {after:?}"));
}

/// ⌃H ⌃J ⌃K ⌃L from the chat composer in insert mode (where switching to
/// a chat tab leaves you) go to the next pane, typing nothing.
async fn composer_pane_key_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let composer_focus = cx.update(|cx| pane.read(cx).composer.read(cx).focus_handle(cx));
    r.focus(pane, cx);
    esc(r, cx).await;
    r.focus(pane, cx);
    typed(r, "i", cx).await;
    let mode = cx.update(|cx| pane.read(cx).composer.read(cx).vim_mode_for_test());
    let text = r.composer_text(pane, cx);
    let from = r.d.active(cx).0;
    for ch in ['l', 'h', 'j', 'k'] {
        ctrl(r, ch, cx).await;
        r.d.frames(150, cx).await;
        if !focused(r, &composer_focus, cx) {
            break;
        }
    }
    // Focus left the chat for another kind of pane (the active pane may
    // already have been that pane: keys move from where focus is).
    let left = !focused(r, &composer_focus, cx) && r.d.active(cx).1 != "chat";
    r.d.ok(
        "chat: ⌃H/J/K/L from the composer in insert mode go to the next pane, typing nothing",
        mode == Some(editor_core::vim::Mode::Insert) && left && r.composer_text(pane, cx) == text,
        format!(
            "mode {mode:?}; left {left}; text {:?} → {:?}; groups {}; active {from} → {}",
            text,
            r.composer_text(pane, cx),
            r.d.read(cx, |ws, _| ws.visible_group_count()),
            r.d.active(cx).0
        ),
    );
}

/// Vim mode: the pointer going into a pane focuses it (a tiling window
/// manager's focus follows mouse).
async fn hover_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    // gpui's own pointer moves (as `ui_hover_check`): an off-screen
    // verification window gets no AppKit mouse-moved events.
    let move_to = |r: &Run, x: f32, y: f32, cx: &mut AsyncApp| {
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
    };
    // The pointer out of every pane (the window's corner), and focus on
    // another pane than the chat (F6).
    move_to(r, 2., 2., cx);
    r.d.frames(100, cx).await;
    for _ in 0..6 {
        if r.d.active(cx).1 != "chat" {
            break;
        }
        r.d.key(97, "\u{F709}", 0);
        r.d.frames(150, cx).await;
    }
    let (from, kind, _) = r.d.active(cx);
    let Some(bounds) = r.bounds(pane, cx) else {
        r.d.skip("hover: the pointer focuses the pane it goes into", "the chat isn't drawn");
        return;
    };
    if kind == "chat" {
        r.d.ok("hover: the pointer focuses the pane it goes into", false, "F6 never left the chat");
        return;
    }
    let (x, y) = (f32::from(bounds.center().x), f32::from(bounds.center().y));
    move_to(r, x - 4., y, cx);
    r.d.frames(100, cx).await;
    move_to(r, x, y, cx);
    r.d.frames(300, cx).await;
    let (to, kind_after, _) = r.d.active(cx);
    r.d.ok(
        "hover: the pointer focuses the pane it goes into",
        to != from && kind_after == "chat",
        format!("{kind} {from} → {kind_after} {to}"),
    );

    // Onto a web page: its native surface stops gpui's hit test, so the page
    // tells the workspace (`BrowserPaneEvent::PointerEntered`).
    let page = r.d.read(cx, |ws, app| {
        ws.ordered_panes().into_iter().find_map(|id| {
            let browser = ws.browser_for_test(&id)?;
            let origin = browser.read(app).page_origin()?;
            (ws.active_pane().as_deref() != Some(id.as_str())).then_some((id, origin))
        })
    });
    match page {
        Some((id, origin)) => {
            move_to(r, origin.0 + 40., origin.1 + 40., cx);
            r.d.frames(100, cx).await;
            move_to(r, origin.0 + 44., origin.1 + 44., cx);
            r.d.frames(300, cx).await;
            let active = r.d.read(cx, |ws, _| ws.active_pane());
            r.d.ok(
                "hover: the pointer onto a web page focuses its pane",
                active.as_deref() == Some(id.as_str()),
                format!("{active:?} want {id}"),
            );
        }
        None => r.d.skip("hover: the pointer onto a web page focuses its pane", "no other browser pane on screen"),
    }
}

/// Two local pages: a link to the second, a field, and a record of the
/// keys the page itself saw (Escape and `f`), in `data-` attributes.
fn write_pages(dir: &std::path::Path) -> (String, String) {
    let _ = std::fs::create_dir_all(dir);
    let recorder = "<script>let n={};const k=(p,e)=>{n[p+e.key]=(n[p+e.key]||0)+1;document.body.dataset.keys=JSON.stringify(n)};addEventListener('keydown',e=>k('',e),true);addEventListener('keyup',e=>k('up:',e),true)</script>";
    let first = format!(
        "<!doctype html><title>One</title><body style='height:3000px;margin:0'><a id=next href='two.html' style='display:block;margin:40px;font-size:24px'>To page two</a><input id=field style='margin:40px;font-size:20px'><button id=stay onclick='this.dataset.clicked=1' style='display:block;margin:40px;font-size:20px'>Stays here</button>{recorder}</body>"
    );
    let second = format!("<!doctype html><title>Two</title><body><p>Page two</p>{recorder}</body>");
    let _ = std::fs::write(dir.join("one.html"), first);
    let _ = std::fs::write(dir.join("two.html"), second);
    (format!("file://{}", dir.join("one.html").display()), format!("file://{}", dir.join("two.html").display()))
}

async fn page_steps(r: &mut Run, cx: &mut AsyncApp) {
    let (one, two) = write_pages(&crate::checks::chat::check::scratch_dir().join("pages"));
    r.d.act(cx, |ws, window, cx| ws.open_web(&one, browser_data::Transition::Typed, None, window, cx));
    let id = r.d.read(cx, |ws, _| ws.active_pane());
    let Some(browser) = id.and_then(|id| r.d.read(cx, |ws, _| ws.browser_for_test(&id))) else {
        r.d.ok("page: a web page opens", false, "none");
        return;
    };
    r.d.until(10000, cx, |cx| cx.update(|cx| browser.read(cx).has_loaded_page()) && page_url(&browser, cx).ends_with("one.html")).await;
    let page_focus = cx.update(|cx| browser.read(cx).page_focus_for_test());
    focus(r, &page_focus, cx);
    r.d.frames(500, cx).await;
    let normal = page_mode(&browser, cx);

    // `f`: hints; typing the link's label follows it.
    typed(r, "f", cx).await;
    r.d.until(2000, cx, |cx| cx.update(|cx| browser.read(cx).hints_for_test().is_some())).await;
    let hints = cx.update(|cx| browser.read(cx).hints_for_test()).unwrap_or_default();
    r.d.shot("vim-page-hints", None, cx).await;
    if let Some(label) = hints.first() {
        typed(r, label, cx).await;
    }
    r.d.until(5000, cx, |cx| page_url(&browser, cx).ends_with("two.html")).await;
    let followed = page_url(&browser, cx);
    r.d.ok(
        "page: `f` shows hints over the page; typing the link's label follows it",
        normal == crate::browser_pane::PageMode::Normal && !hints.is_empty() && followed == two,
        format!("mode {normal:?} hints {hints:?} url {followed}"),
    );

    // `H`: back.
    r.d.frames(300, cx).await;
    typed(r, "H", cx).await;
    r.d.until(5000, cx, |cx| page_url(&browser, cx).ends_with("one.html")).await;
    r.d.until(3000, cx, |cx| cx.update(|cx| browser.read(cx).has_loaded_page())).await;
    r.d.frames(400, cx).await;
    r.d.ok("page: `H` goes back", page_url(&browser, cx) == one, page_url(&browser, cx));

    // A hint's click leaves no hover behind: the page's pointer goes back to
    // the real one (here, outside the page).
    focus(r, &page_focus, cx);
    typed(r, "f", cx).await;
    r.d.until(2000, cx, |cx| cx.update(|cx| browser.read(cx).hints_for_test().is_some())).await;
    let labels = cx.update(|cx| browser.read(cx).hints_for_test()).unwrap_or_default();
    if let Some(label) = labels.last() {
        typed(r, label, cx).await;
    }
    r.d.frames(300, cx).await;
    let state = page_eval(
        &browser,
        "(document.getElementById('stay').dataset.clicked || '0') + ' ' + document.getElementById('stay').matches(':hover')",
        cx,
    )
    .await;
    r.d.ok(
        "page: a hint's click on a button clicks it and leaves no hover behind",
        state.contains("1 false"),
        format!("{labels:?}: {state}"),
    );

    // `f` from the pane rather than the page (its header, or after ⌃W):
    // the hints still take the next keys, so Esc clears them; and they go
    // when focus leaves the page.
    let pane_focus = cx.update(|cx| browser.read(cx).focus_handle(cx));
    focus(r, &pane_focus, cx);
    r.d.frames(200, cx).await;
    typed(r, "f", cx).await;
    r.d.until(2000, cx, |cx| cx.update(|cx| browser.read(cx).hints_for_test().is_some())).await;
    let shown = cx.update(|cx| browser.read(cx).hints_for_test().is_some());
    esc(r, cx).await;
    r.d.frames(100, cx).await;
    let cleared = cx.update(|cx| browser.read(cx).hints_for_test().is_none());
    typed(r, "f", cx).await;
    r.d.until(2000, cx, |cx| cx.update(|cx| browser.read(cx).hints_for_test().is_some())).await;
    let shown_again = cx.update(|cx| browser.read(cx).hints_for_test().is_some());
    focus(r, &pane_focus, cx);
    r.d.frames(100, cx).await;
    let blurred = cx.update(|cx| browser.read(cx).hints_for_test().is_none());
    r.d.ok(
        "page: hints from `f` on the pane close with Esc, and when focus leaves the page",
        shown && cleared && shown_again && blurred,
        format!("shown {shown} esc-cleared {cleared} shown again {shown_again} blur-cleared {blurred}"),
    );

    // `gi`: the field takes typed keys; Esc goes back to normal.
    focus(r, &page_focus, cx);
    typed(r, "gi", cx).await;
    r.d.until(2000, cx, |cx| page_mode(&browser, cx) == crate::browser_pane::PageMode::Insert).await;
    let insert = page_mode(&browser, cx);
    typed(r, "jkf", cx).await;
    r.d.frames(200, cx).await;
    let value = page_eval(&browser, "document.getElementById('field').value", cx).await;
    esc(r, cx).await;
    let after_esc = page_mode(&browser, cx);
    typed(r, "j", cx).await;
    r.d.frames(300, cx).await;
    let value_after = page_eval(&browser, "document.getElementById('field').value", cx).await;
    let scrolled = page_eval(&browser, "(document.scrollingElement || document.documentElement).scrollTop", cx).await;
    r.d.ok(
        "page: a focused field takes typed keys; Esc returns to normal, where `j` scrolls",
        insert == crate::browser_pane::PageMode::Insert
            && value == "\"jkf\""
            && after_esc == crate::browser_pane::PageMode::Normal
            && value_after == "\"jkf\""
            && scrolled.parse::<f64>().unwrap_or(0.) > 0.,
        format!("{insert:?} {value} → {after_esc:?} {value_after} scrollTop {scrolled}"),
    );

    // `i`: passthrough, every key the page's until Esc.
    typed(r, "i", cx).await;
    let pass = page_mode(&browser, cx);
    let before = page_eval(&browser, KEYS_SEEN, cx).await;
    typed(r, "f", cx).await;
    r.d.frames(200, cx).await;
    let hints = cx.update(|cx| browser.read(cx).hints_for_test());
    let after = page_eval(&browser, KEYS_SEEN, cx).await;
    esc(r, cx).await;
    let back = page_mode(&browser, cx);
    r.d.ok(
        "page: `i` passes keys to the page (`f` shows no hints) until Esc",
        pass == crate::browser_pane::PageMode::Passthrough
            && hints.is_none()
            && keys_seen(&after)["f"].as_u64() > keys_seen(&before)["f"].as_u64()
            && back == crate::browser_pane::PageMode::Normal,
        format!("{pass:?} hints {hints:?} keys {before} → {after}, then {back:?}"),
    );

    // Passthrough, then the address bar: Escape puts the address back, a
    // second returns to the page, a third leaves passthrough (Macklin was
    // stuck in the field).
    focus(r, &page_focus, cx);
    typed(r, "i", cx).await;
    let pass = page_mode(&browser, cx);
    if let Some((code, _)) = crate::checks::code::check::key_code('l') {
        r.d.key(code, "l", crate::checks::code::check::CMD);
    }
    r.d.frames(150, cx).await;
    let address_focus = cx.update(|cx| browser.read(cx).address.read(cx).focus_handle(cx));
    let in_bar = focused(r, &address_focus, cx);
    typed(r, "zzz", cx).await;
    esc(r, cx).await;
    let url = page_url(&browser, cx);
    let reverted = cx.update(|cx| browser.read(cx).address.read(cx).value().to_string()) == url;
    esc(r, cx).await;
    let on_page = focused(r, &page_focus, cx);
    esc(r, cx).await;
    let normal = page_mode(&browser, cx);
    r.d.ok(
        "page: in passthrough, Escape gets out of the address bar (address back, then the page), then out of passthrough",
        pass == crate::browser_pane::PageMode::Passthrough
            && in_bar
            && reverted
            && on_page
            && normal == crate::browser_pane::PageMode::Normal,
        format!("{pass:?}; in bar {in_bar}; reverted {reverted}; on page {on_page}; then {normal:?}"),
    );

    // Esc with nothing pending goes to the page (a fullscreen video's exit).
    let before = page_eval(&browser, KEYS_SEEN, cx).await;
    esc(r, cx).await;
    r.d.frames(200, cx).await;
    let after = page_eval(&browser, KEYS_SEEN, cx).await;
    let escapes = |s: &str| keys_seen(s)["Escape"].as_u64().unwrap_or(0);
    r.d.ok("page: Esc with nothing pending reaches the page", escapes(&after) == escapes(&before) + 1, format!("{before} → {after}"));

    // Space is the leader: neither its press nor its release reaches the
    // page (YouTube pauses on the release), nor the Esc that closes
    // which-key.
    let before = page_eval(&browser, KEYS_SEEN, cx).await;
    space(r, cx).await;
    let leader = r.d.with_window(cx, |window, cx| crate::vim_layer::which_key_for_test(window, cx)).flatten().is_some();
    esc(r, cx).await;
    r.d.frames(200, cx).await;
    let after = page_eval(&browser, KEYS_SEEN, cx).await;
    let seen = |s: &str, k: &str| keys_seen(s)[k].as_u64().unwrap_or(0);
    let leaked = [" ", "up: ", "Escape", "up:Escape"].iter().any(|k| seen(&after, k) != seen(&before, k));
    r.d.ok(
        "page: Space opens the leader; the page sees none of its press or release",
        leader && !leaked,
        format!("which-key {leader}; {before} → {after}"),
    );

    // `t` opens the launcher over the page. The pointer moving over the page
    // under it leaves focus in the launcher (overlays take all input), and
    // `t` again can't stack a second one.
    // The pointer starts off the page (the window's corner), so going onto
    // it under the launcher is a new arrival.
    let corner =
        PlatformInput::MouseMove(MouseMoveEvent { position: point(px(2.), px(2.)), pressed_button: None, modifiers: Modifiers::default() });
    r.d.with_window(cx, |window, cx| {
        window.dispatch_event(corner, cx);
    });
    focus(r, &page_focus, cx);
    r.d.frames(150, cx).await;
    let opened = crate::workspace::launcher_popup::opened_for_test();
    let active_before = r.d.read(cx, |ws, _| ws.active_pane());
    typed(r, "t", cx).await;
    r.d.until(2000, cx, |cx| cx.update(|cx| crate::workspace::launcher_popup::current(cx).is_some())).await;
    let origin = cx.update(|cx| browser.read(cx).page_origin()).unwrap_or((300., 300.));
    for (dx, dy) in [(20., 20.), (60., 60.), (120., 90.)] {
        let event = PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(origin.0 + dx), px(origin.1 + dy)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
        r.d.frames(80, cx).await;
    }
    let in_launcher = r.d.with_window(cx, |window, _cx| !window.context_stack().iter().any(|c| c.contains("BrowserPane"))).unwrap_or(false);
    let active_after = r.d.read(cx, |ws, _| ws.active_pane());
    typed(r, "t", cx).await;
    r.d.frames(200, cx).await;
    let opens = crate::workspace::launcher_popup::opened_for_test() - opened;
    esc(r, cx).await;
    esc(r, cx).await;
    r.d.frames(200, cx).await;
    r.d.ok(
        "page: the launcher keeps focus while the pointer moves over the page under it, and never stacks",
        opens == 1 && in_launcher && active_after == active_before,
        format!("opened {opens}; focus in launcher {in_launcher}; active {active_before:?} → {active_after:?}"),
    );

    // Chromium's view taking the window's first responder (it can, through
    // the view bridge): the pane takes it back, so keys reach the app again.
    let stolen = r.d.with_window(cx, |window, cx| browser.read(cx).steal_first_responder_for_test(window)).flatten();
    r.d.frames(600, cx).await;
    let back =
        r.d.with_window(cx, |window, _| crate::browser_pane::BrowserPane::gpui_has_first_responder_for_test(window)).unwrap_or(false);
    match stolen {
        Some(true) => {
            r.d.ok("page: the window's first responder taken by the page's view comes back to the app", back, format!("back {back}"))
        }
        other => r.d.skip(
            "page: the window's first responder taken by the page's view comes back to the app",
            format!("no view in the page accepted it ({other:?})"),
        ),
    }

    // A page with a player keeps Space (play and pause); the Audio panel
    // lists it while paused.
    let dir = crate::checks::chat::check::scratch_dir().join("pages");
    let recorder = "<script>let n={};const k=(p,e)=>{n[p+e.key]=(n[p+e.key]||0)+1;document.body.dataset.keys=JSON.stringify(n)};addEventListener('keydown',e=>k('',e),true);addEventListener('keyup',e=>k('up:',e),true)</script>";
    // The tone is made in the page, as the engine check's (`engine_ui_check`).
    let player = format!(
        "<!doctype html><title>Player</title><body>{recorder}<script>{{const len=8000,b=new ArrayBuffer(44+len),d=new DataView(b),w=(o,t)=>[...t].forEach((c,i)=>d.setUint8(o+i,c.charCodeAt(0)));w(0,'RIFF');d.setUint32(4,36+len,true);w(8,'WAVEfmt ');d.setUint32(16,16,true);d.setUint16(20,1,true);d.setUint16(22,1,true);d.setUint32(24,len,true);d.setUint32(28,len,true);d.setUint16(32,1,true);d.setUint16(34,8,true);w(36,'data');d.setUint32(40,len,true);for(let i=0;i<len;i++)d.setUint8(44+i,128);const a=document.createElement('audio');a.loop=true;a.muted=true;a.controls=true;a.src=URL.createObjectURL(new Blob([b],{{type:'audio/wav'}}));document.body.appendChild(a);a.play().then(()=>{{document.title='played';setTimeout(()=>a.pause(),300)}},e=>document.title='err:'+e.name)}}</script></body>"
    );
    let _ = std::fs::write(dir.join("player.html"), player);
    let player_url = format!("file://{}", dir.join("player.html").display());
    cx.update(|cx| browser.read(cx).navigate(&player_url));
    r.d.until(8000, cx, |cx| {
        page_url(&browser, cx).ends_with("player.html") && cx.update(|cx| browser.read(cx).page_state().lock().unwrap().audio.has_player())
    })
    .await;
    r.d.frames(600, cx).await;
    let has = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().audio.has_player());
    let shown = cx.update(|cx| {
        let state = browser.read(cx).page_state();
        let state = state.lock().unwrap();
        state.audio.shown(None)
    });
    focus(r, &page_focus, cx);
    r.d.frames(200, cx).await;
    let before = page_eval(&browser, KEYS_SEEN, cx).await;
    space(r, cx).await;
    r.d.frames(200, cx).await;
    let leader = r.d.with_window(cx, |window, cx| crate::vim_layer::which_key_for_test(window, cx)).flatten().is_some();
    let after = page_eval(&browser, KEYS_SEEN, cx).await;
    if leader {
        esc(r, cx).await;
    }
    let page_saw_space = seen(&after, " ") != seen(&before, " ");
    // `M` mutes through the app (the Audio panel shows it), and again unmutes.
    focus(r, &page_focus, cx);
    typed(r, "M", cx).await;
    r.d.frames(200, cx).await;
    let muted = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().audio.muted);
    typed(r, "M", cx).await;
    r.d.frames(200, cx).await;
    let unmuted = !cx.update(|cx| browser.read(cx).page_state().lock().unwrap().audio.muted);
    r.d.ok(
        "page: with a player, Space is still the leader; `M` mutes the page in the Audio panel and unmutes it; the panel lists the paused page",
        has && shown && leader && !page_saw_space && muted && unmuted,
        format!("player {has}; panel {shown}; which-key {leader}; page saw Space {page_saw_space}; muted {muted} unmuted {unmuted}"),
    );
}

/// Regular mode, after Vim mode goes off: pages and the terminal as before.
pub(super) async fn regular_steps(r: &mut Run, cx: &mut AsyncApp) {
    let browser = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find_map(|id| ws.browser_for_test(&id)));
    if let Some(browser) = browser {
        let page_focus = cx.update(|cx| browser.read(cx).page_focus_for_test());
        r.d.act(cx, |ws, window, cx| {
            if let Some(id) = ws.ordered_panes().into_iter().find(|id| ws.browser_for_test(id).is_some()) {
                ws.activate(&id, true, window, cx);
            }
        });
        focus(r, &page_focus, cx);
        r.d.frames(200, cx).await;
        typed(r, "f", cx).await;
        r.d.frames(300, cx).await;
        let hints = cx.update(|cx| browser.read(cx).hints_for_test());
        r.d.ok("regular mode: `f` on a page shows no hints", hints.is_none(), format!("{hints:?}"));
        // ⌘← is Back while no field has focus, and the field's own in one.
        let (one, two) = write_pages(&crate::checks::chat::check::scratch_dir().join("pages"));
        browser.update(cx, |b, _| b.navigate_as(&one, browser_data::Transition::Typed));
        r.d.until(6000, cx, |cx| page_url(&browser, cx) == one && cx.update(|cx| browser.read(cx).has_loaded_page())).await;
        browser.update(cx, |b, _| b.navigate_as(&two, browser_data::Transition::Typed));
        r.d.until(6000, cx, |cx| page_url(&browser, cx) == two && cx.update(|cx| browser.read(cx).has_loaded_page())).await;
        r.d.frames(300, cx).await;
        focus(r, &page_focus, cx);
        r.d.frames(200, cx).await;
        r.d.key(123, "\u{F702}", CMD);
        r.d.until(5000, cx, |cx| page_url(&browser, cx) == one && cx.update(|cx| browser.read(cx).has_loaded_page())).await;
        let back = page_url(&browser, cx);
        r.d.frames(300, cx).await;
        page_eval(&browser, "document.getElementById('field').focus()", cx).await;
        r.d.until(3000, cx, |cx| cx.update(|cx| browser.read(cx).page_state().lock().unwrap().editable)).await;
        r.d.frames(200, cx).await;
        focus(r, &page_focus, cx);
        r.d.key(124, "\u{F703}", CMD);
        r.d.frames(800, cx).await;
        let stayed = page_url(&browser, cx);
        r.d.ok(
            "regular mode: ⌘← goes back on a page; in a field ⌘→ stays the field's",
            back == one && stayed == one,
            format!("back {back}; in the field {stayed}"),
        );
    }
    let terminal = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find_map(|id| ws.terminal(&id)));
    if let Some(terminal) = terminal {
        let id = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.terminal(id).is_some()));
        if let Some(id) = id {
            r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
        }
        let term_focus = cx.update(|cx| terminal.read(cx).focus_handle.clone());
        focus(r, &term_focus, cx);
        r.d.frames(200, cx).await;
        let (backslash, _) = crate::checks::code::check::key_code('\\').unwrap();
        r.d.key(backslash, "\\", CTRL);
        ctrl(r, 'n', cx).await;
        let normal = cx.update(|cx| terminal.read(cx).in_normal());
        r.d.ok("regular mode: ⌃\\ ⌃N leaves the terminal in the shell", !normal, format!("normal {normal}"));
    }
}
