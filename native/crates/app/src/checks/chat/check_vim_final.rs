//! The third pass of Vim mode (docs/keymaps.md → What shipped; November 3,
//! 2026), after the applets' steps in `NOTOLIBRA_CHAT_TEST=vim`, through
//! real key events. Each step sets up its own note, file or pane:
//!
//! - the engine's host requests in a note: `:%!sort` (a filter through the
//!   user's shell), `:r !echo`, `:!printf` (its output in a list),
//!   `:s///gc` answered `y` `n` `y`, `q:` choosing an older line, Up in the
//!   `:` prompt, `:set tw=` then `gqq`, `:r` and `:e` with a file,
//!   global marks across notes (`mA`, `'A`), and a named register put in
//!   Code (`"qyy`, `"qp`);
//! - `=` on a list, the insert-mode completion menu, `gj` over a wrapped
//!   line, a macro whose replayed Enter continues a list;
//! - Toggle task (⌥⌘↵, `Space e x`), Move line (⌥↓, `[e`), Comment (⌘/,
//!   `gcc`), and folds (`zc` `zo` `zM` `zR`);
//! - Reading view's `j` `G` `gg`;
//! - Code's `=` and back (⌃−) after `G`;
//! - the chat's `H` and `L` between two chats;
//! - the palette's Recently closed scope (`Space d U`, ↵ reopens);
//! - a PDF reloaded keeps getting its text model;
//! - a Drawing: a tapped Space opens the leader, Space held while dragging
//!   pans (and opens nothing), and its text field has normal mode.

use crate::checks::chat::check::vim::*;
use crate::checks::code::check::{ALT, CMD, CTRL};
use crate::host::LinkOptions;
#[allow(unused_imports)]
use chat_model::Role;
use editor_core::vim::Mode;
#[allow(unused_imports)]
use gpui_kit::*;

const ESCAPE: u16 = 53;
const RETURN: u16 = 36;
const SPACE: u16 = 49;
const UP: u16 = 126;
const DOWN: u16 = 125;

async fn typed(r: &Run, text: &str, cx: &mut AsyncApp) {
    r.d.type_text(text);
    r.d.frames(120, cx).await;
}

async fn esc(r: &Run, cx: &mut AsyncApp) {
    r.d.key(ESCAPE, "\u{1b}", 0);
    r.d.frames(80, cx).await;
}

async fn enter(r: &Run, cx: &mut AsyncApp) {
    r.d.key(RETURN, "\r", 0);
    r.d.frames(120, cx).await;
}

/// ⌃ and a letter.
async fn ctrl(r: &Run, letter: char, cx: &mut AsyncApp) {
    let (code, _) = crate::checks::code::check::key_code(letter).unwrap();
    r.d.key(code, &letter.to_string(), CTRL);
    r.d.frames(80, cx).await;
}

/// A `:` command and Enter.
async fn ex(r: &Run, line: &str, cx: &mut AsyncApp) {
    typed(r, &format!(":{line}"), cx).await;
    enter(r, cx).await;
}

fn focus(r: &Run, handle: &FocusHandle, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| window.focus(handle, cx));
    r.d.draw();
}

fn which_key(r: &Run, cx: &mut AsyncApp) -> Option<(String, bool)> {
    r.d.with_window(cx, |window, cx| crate::vim_layer::which_key_for_test(window, cx)).flatten()
}

fn list(r: &Run, cx: &mut AsyncApp) -> Option<(String, Vec<String>, usize)> {
    r.d.with_window(cx, |window, cx| crate::vim_layer::list_for_test(window, cx)).flatten()
}

/// A note opened in its own tab, its editor focused in normal mode.
async fn open_note(
    r: &mut Run,
    name: &str,
    text: &str,
    cx: &mut AsyncApp,
) -> Option<(Entity<crate::note_pane::NotePane>, Entity<crate::editor::NoteEditor>)> {
    let path = r.vault.join(name);
    let _ = std::fs::write(&path, text);
    let kept = LinkOptions { keep: true, background: false, side: false };
    r.d.act(cx, |ws, window, cx| ws.open_note(&path, None, kept, None, false, window, cx));
    r.d.until(3000, cx, |cx| {
        r.d.read(cx, |ws, app| {
            ws.active_pane().and_then(|id| ws.note(&id)).is_some_and(|n| n.read(app).open_path().as_deref() == Some(path.as_path()))
        })
    })
    .await;
    let note = r.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)))?;
    let editor = cx.update(|cx| note.read(cx).editor());
    r.d.until(3000, cx, |cx| cx.update(|cx| editor.read(cx).text() == text)).await;
    let handle = cx.update(|cx| editor.read(cx).focus_handle(cx));
    focus(r, &handle, cx);
    r.d.frames(150, cx).await;
    Some((note, editor))
}

fn text_of(editor: &Entity<crate::editor::NoteEditor>, cx: &mut AsyncApp) -> String {
    cx.update(|cx| editor.read(cx).text().to_owned())
}

/// A fresh note with `text` (the note pane's text CRDT follows only the
/// editor's own edits, so a step starts from a file rather than replacing
/// an open note's text).
async fn fresh(r: &mut Run, text: &str, cx: &mut AsyncApp) -> Option<Entity<crate::editor::NoteEditor>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let name = format!("Vim step {}.md", N.fetch_add(1, Ordering::Relaxed));
    open_note(r, &name, text, cx).await.map(|(_, editor)| editor)
}

pub(super) async fn final_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    replaced_text_steps(r, cx).await;
    request_steps(r, cx).await;
    editing_steps(r, cx).await;
    line_steps(r, cx).await;
    reading_steps(r, cx).await;
    code_steps(r, cx).await;
    chat_history_steps(r, pane, cx).await;
    closed_steps(r, cx).await;
    pdf_reload_steps(r, cx).await;
    canvas_steps(r, cx).await;
    capture_steps(r, pane, cx).await;
}

/// An open note's whole text replaced (`set_text`), then typed into: the
/// shared text follows (it diffs once), and nothing panics. The next key
/// used to land on the CRDT's old, shorter text, past its end.
async fn replaced_text_steps(r: &mut Run, cx: &mut AsyncApp) {
    let Some((note, editor)) = open_note(r, "Vim replaced.md", "a\n", cx).await else {
        r.d.ok("replaced text: a note opens", false, "none");
        return;
    };
    cx.update(|cx| editor.update(cx, |editor, cx| editor.set_text("a much longer text\n".to_owned(), cx)));
    r.d.frames(150, cx).await;
    typed(r, "Ax", cx).await;
    esc(r, cx).await;
    r.d.frames(300, cx).await;
    let shown = text_of(&editor, cx);
    let shared = cx.update(|cx| note.read(cx).shared_text_for_test(cx));
    r.d.ok(
        "replaced text: typing after a note's text is replaced reaches the shared text, without a panic",
        shown == "a much longer textx\n" && shared.as_deref().is_none_or(|s| s.ends_with("a much longer textx\n")),
        format!("editor {shown:?} shared {shared:?}"),
    );
}

async fn request_steps(r: &mut Run, cx: &mut AsyncApp) {
    let Some((_, editor)) = open_note(r, "Vim requests.md", "c\nb\na\n", cx).await else {
        r.d.ok("requests: a note opens", false, "none");
        return;
    };
    // `:%!sort`: a filter through the user's shell, in the vault.
    ex(r, "%!sort", cx).await;
    let sorted = r.d.until(6000, cx, |cx| text_of(&editor, cx) == "a\nb\nc\n").await.is_some();
    r.d.ok("requests: `:%!sort` filters the lines through the shell", sorted, format!("{:?}", text_of(&editor, cx)));
    // `:r !echo hi`: the command's output below the cursor's line.
    typed(r, "gg", cx).await;
    ex(r, "r !echo hi", cx).await;
    let read = r.d.until(6000, cx, |cx| text_of(&editor, cx) == "a\nhi\nb\nc\n").await.is_some();
    r.d.ok("requests: `:r !echo hi` reads the output in", read, format!("{:?}", text_of(&editor, cx)));
    // `:!cmd`: several lines of output show in a list; Esc closes it.
    ex(r, "!printf 'one\\ntwo\\n'", cx).await;
    r.d.until(6000, cx, |cx| list(r, cx).is_some()).await;
    let shown = list(r, cx);
    r.d.shot("vim-shell-output", None, cx).await;
    esc(r, cx).await;
    let closed = list(r, cx).is_none();
    r.d.ok(
        "requests: `:!printf` shows its output in a list; Esc closes it",
        shown.as_ref().is_some_and(|(_, items, _)| items == &["one", "two"]) && closed && text_of(&editor, cx) == "a\nhi\nb\nc\n",
        format!("{shown:?} closed {closed}"),
    );
    // `:s///gc`: the prompt asks about each match; y n y.
    let Some(editor) = fresh(r, "a a a\n", cx).await else { return };
    ex(r, "s/a/b/gc", cx).await;
    let asking = cx.update(|cx| editor.read(cx).vim_confirm_for_test());
    let message = cx.update(|cx| editor.read(cx).vim_message_for_test()).unwrap_or_default();
    r.d.shot("vim-confirm", None, cx).await;
    typed(r, "yny", cx).await;
    let after = text_of(&editor, cx);
    let done = cx.update(|cx| editor.read(cx).vim_confirm_for_test()).is_none();
    r.d.ok(
        "requests: `:s/a/b/gc` highlights each match and takes y n y",
        asking == Some((0, 1)) && message.contains("replace with b") && after == "b a b\n" && done,
        format!("{asking:?} {message:?} {after:?} done {done}"),
    );
    // `q:`: the history; `k` and Enter run the older line.
    ex(r, "set tw=30", cx).await;
    ex(r, "set tw=50", cx).await;
    typed(r, "q:", cx).await;
    let window = list(r, cx);
    r.d.shot("vim-history-window", None, cx).await;
    typed(r, "k", cx).await;
    enter(r, cx).await;
    let width = crate::vim_app::options().text_width;
    r.d.ok(
        "requests: `q:` lists the history; `k` ↵ runs the line before the last",
        window.as_ref().is_some_and(|(_, items, at)| items.last().map(String::as_str) == Some("set tw=50") && *at + 1 == items.len())
            && width == 30
            && list(r, cx).is_none(),
        format!("{window:?} tw {width}"),
    );
    // Up in the `:` prompt recalls the last line (`q:` ran `set tw=30`
    // last, which moved it to the history's end).
    typed(r, ":", cx).await;
    r.d.key(UP, "\u{f700}", 0);
    r.d.frames(120, cx).await;
    let recalled = cx.update(|cx| editor.read(cx).vim_prompt_for_test().map(|p| p.read(cx).text(cx)));
    esc(r, cx).await;
    r.d.ok("requests: Up in the `:` prompt recalls the last command", recalled.as_deref() == Some("set tw=30"), format!("{recalled:?}"));
    // `:set tw=20` is the app's: `gqq` wraps at 20.
    let Some(editor) = fresh(r, "one two three four five six seven eight\n", cx).await else { return };
    ex(r, "set tw=20", cx).await;
    typed(r, "gggqq", cx).await;
    let wrapped = text_of(&editor, cx);
    ex(r, "set tw=80", cx).await;
    r.d.ok(
        "requests: `:set tw=20` then `gqq` wraps at 20 columns",
        wrapped.lines().count() > 1 && wrapped.lines().all(|l| l.chars().count() <= 20),
        format!("{wrapped:?}"),
    );
    // `:r` a file, by its name beside the note.
    let _ = std::fs::write(r.vault.join("Vim other.md"), "from the other note\n");
    let Some(editor) = fresh(r, "one\ntwo\nthree\n", cx).await else { return };
    typed(r, "gg", cx).await;
    ex(r, "r Vim other.md", cx).await;
    let read = text_of(&editor, cx);
    r.d.ok("requests: `:r Vim other.md` reads the file in", read == "one\nfrom the other note\ntwo\nthree\n", format!("{read:?}"));
    // Global marks: `mA` here, `'A` from another note comes back.
    let Some(editor) = fresh(r, "one\ntwo\nthree\n", cx).await else { return };
    let here =
        r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path())).unwrap_or_default();
    typed(r, "ggjmA", cx).await;
    let mark = crate::vim_app::mark('A');
    let Some((_, other)) = open_note(r, "Vim other.md", "from the other note\n", cx).await else {
        r.d.ok("requests: the other note opens", false, "none");
        return;
    };
    typed(r, "'A", cx).await;
    r.d.until(3000, cx, |cx| {
        r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path())) == Some(here.clone())
    })
    .await;
    r.d.frames(300, cx).await;
    let back = r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path()));
    let head = cx.update(|cx| editor.read(cx).selection_for_test());
    r.d.ok(
        "requests: `mA` saves a global mark; `'A` from another note opens it at the line",
        mark.as_ref().is_some_and(|m| m.path == here && m.line == 2) && back.as_ref() == Some(&here) && head.1 == 4,
        format!("{mark:?} back {back:?} head {head:?}"),
    );
    // `:e Vim other.md`: the file, in this pane's group.
    let handle = cx.update(|cx| editor.read(cx).focus_handle(cx));
    focus(r, &handle, cx);
    ex(r, "e Vim other.md", cx).await;
    r.d.frames(300, cx).await;
    let opened = r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path()));
    r.d.ok("requests: `:e Vim other.md` opens the file", opened == Some(r.vault.join("Vim other.md")), format!("{opened:?}"));
    // A named register is the app's: `"qyy` in the note `:e` opened, `"qp` in Code.
    let shown =
        r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).map(|n| n.read(app).editor().read(app).focus_handle(app)));
    if let Some(shown) = shown {
        focus(r, &shown, cx);
        r.d.frames(100, cx).await;
    }
    typed(r, "gg\"qyy", cx).await;
    let _ = std::fs::write(r.vault.join("Code/registers.py"), "x = 1\n");
    r.d.act(cx, |ws, window, cx| ws.open_code_as("Code/registers.py", None, LinkOptions::default(), false, false, window, cx));
    let code_of =
        |ws: &crate::workspace::PaneWorkspace, app: &App| ws.active_pane().and_then(|id| ws.code(&id)).and_then(|c| c.read(app).editor());
    r.d.until(3000, cx, |cx| r.d.read(cx, |ws, app| code_of(ws, app).is_some_and(|e| e.read(app).text_for_test() == "x = 1\n"))).await;
    if let Some(code) = r.d.read(cx, code_of) {
        let handle = cx.update(|cx| code.read(cx).focus_handle(cx));
        focus(r, &handle, cx);
        r.d.frames(200, cx).await;
        typed(r, "\"qp", cx).await;
        let text = cx.update(|cx| code.read(cx).text_for_test());
        r.d.ok(
            "requests: `\"qyy` in a note and `\"qp` in Code share the register",
            text == "x = 1\nfrom the other note\n",
            format!("{text:?}"),
        );
    } else {
        r.d.ok("requests: the code file opens", false, "none");
    }
    let _ = other;
}

async fn editing_steps(r: &mut Run, cx: &mut AsyncApp) {
    let Some((_, editor)) = open_note(r, "Vim editing.md", "- a\n      - b\n", cx).await else {
        r.d.ok("editing: a note opens", false, "none");
        return;
    };
    // `=` re-indents a list to its parents' text.
    typed(r, "gg=G", cx).await;
    let text = text_of(&editor, cx);
    r.d.ok("editing: `gg=G` re-indents the list", text == "- a\n  - b\n", format!("{text:?}"));
    // ⌃X⌃N: the completion menu, drawn while it completes.
    let Some(editor) = fresh(r, "alpha alpine\n\n", cx).await else { return };
    typed(r, "Gial", cx).await;
    ctrl(r, 'x', cx).await;
    ctrl(r, 'n', cx).await;
    r.d.frames(120, cx).await;
    let menu = cx.update(|cx| editor.read(cx).vim_completion_for_test());
    r.d.shot("vim-completion", None, cx).await;
    esc(r, cx).await;
    r.d.ok("editing: ⌃X⌃N shows the completion menu of the text's words", menu == Some(2), format!("{menu:?}"));
    // `gj` moves a display line within a wrapped line.
    let long = "word ".repeat(200);
    let Some(editor) = fresh(r, &format!("{long}\nnext\n"), cx).await else { return };
    r.d.frames(200, cx).await;
    typed(r, "gg0gj", cx).await;
    let (_, head) = cx.update(|cx| editor.read(cx).selection_for_test());
    r.d.ok(
        "editing: `gj` moves down a wrapped row, within the line",
        head > 0 && (head as usize) < long.len(),
        format!("head {head} of {}", long.len()),
    );
    // A macro: its replayed Enter continues the list, as typing does.
    let Some(editor) = fresh(r, "- one\n", cx).await else { return };
    typed(r, "ggqaA\ntwo", cx).await;
    esc(r, cx).await;
    typed(r, "q@a", cx).await;
    r.d.frames(150, cx).await;
    let text = text_of(&editor, cx);
    r.d.ok("editing: a macro's replayed Enter continues the list", text == "- one\n- two\n- two\n", format!("{text:?}"));
}

async fn line_steps(r: &mut Run, cx: &mut AsyncApp) {
    let Some((note, editor)) = open_note(r, "Vim lines.md", "- task\none\ntwo\n", cx).await else {
        r.d.ok("lines: a note opens", false, "none");
        return;
    };
    // ⌥⌘↵ and `Space e x`: Toggle task.
    typed(r, "gg", cx).await;
    r.d.key(RETURN, "\r", CMD | ALT);
    r.d.frames(120, cx).await;
    let boxed = text_of(&editor, cx);
    r.d.key(SPACE, " ", 0);
    r.d.frames(80, cx).await;
    typed(r, "ex", cx).await;
    let checked = text_of(&editor, cx);
    r.d.ok(
        "lines: ⌥⌘↵ makes a task; `Space e x` checks it",
        boxed == "- [ ] task\none\ntwo\n" && checked == "- [x] task\none\ntwo\n",
        format!("{boxed:?} {checked:?}"),
    );
    // ⌥↓ and `[e`: Move line.
    typed(r, "j", cx).await;
    r.d.key(DOWN, "\u{f701}", ALT);
    r.d.frames(120, cx).await;
    let moved = text_of(&editor, cx);
    typed(r, "[e", cx).await;
    let back = text_of(&editor, cx);
    r.d.ok(
        "lines: ⌥↓ moves the line down; `[e` moves it back",
        moved == "- [x] task\ntwo\none\n" && back == "- [x] task\none\ntwo\n",
        format!("{moved:?} {back:?}"),
    );
    // ⌘/ and `gcc`: Comment.
    let (slash, _) = crate::checks::code::check::key_code('/').unwrap();
    r.d.key(slash, "/", CMD);
    r.d.frames(120, cx).await;
    let commented = text_of(&editor, cx);
    typed(r, "gcc", cx).await;
    let uncommented = text_of(&editor, cx);
    r.d.ok(
        "lines: ⌘/ comments the line `%% … %%`; `gcc` uncomments it",
        commented == "- [x] task\n%% one %%\ntwo\n" && uncommented == "- [x] task\none\ntwo\n",
        format!("{commented:?} {uncommented:?}"),
    );
    // Folds: `zc` `zo` on a heading, `zM` `zR`.
    let _ = note;
    let Some(editor) = fresh(r, "# Head\nbody\n\n## Sub\nmore\n", cx).await else { return };
    r.d.frames(200, cx).await;
    typed(r, "ggzc", cx).await;
    let one = cx.update(|cx| editor.read(cx).folds_collapsed_for_test());
    typed(r, "zo", cx).await;
    let none = cx.update(|cx| editor.read(cx).folds_collapsed_for_test());
    typed(r, "zM", cx).await;
    let all = cx.update(|cx| editor.read(cx).folds_collapsed_for_test());
    typed(r, "zR", cx).await;
    let open = cx.update(|cx| editor.read(cx).folds_collapsed_for_test());
    r.d.ok(
        "lines: `zc` folds the heading, `zo` opens it, `zM` folds all, `zR` opens all",
        one == vec![0] && none.is_empty() && all.len() >= 2 && open.is_empty(),
        format!("{one:?} {none:?} {all:?} {open:?}"),
    );
}

async fn reading_steps(r: &mut Run, cx: &mut AsyncApp) {
    let text: String = (1..=200).map(|i| format!("Paragraph {i}.\n\n")).collect();
    let Some((note, editor)) = open_note(r, "Vim reading.md", &text, cx).await else {
        r.d.ok("reading: a note opens", false, "none");
        return;
    };
    note.update(cx, |n, cx| n.set_view_for_test(crate::editor::ViewMode::Reading, cx));
    r.d.frames(300, cx).await;
    let handle = cx.update(|cx| editor.read(cx).focus_handle(cx));
    focus(r, &handle, cx);
    r.d.frames(100, cx).await;
    let top = cx.update(|cx| editor.read(cx).scroll_for_test());
    typed(r, "jjj", cx).await;
    let down = cx.update(|cx| editor.read(cx).scroll_for_test());
    typed(r, "G", cx).await;
    let bottom = cx.update(|cx| editor.read(cx).scroll_for_test());
    typed(r, "gg", cx).await;
    let again = cx.update(|cx| editor.read(cx).scroll_for_test());
    note.update(cx, |n, cx| n.set_view_for_test(crate::editor::ViewMode::Live, cx));
    r.d.frames(150, cx).await;
    r.d.ok(
        "reading: `j` scrolls Reading view, `G` to the end, `gg` back",
        top == 0. && down > 0. && bottom > down && again == 0. && text_of(&editor, cx) == text,
        format!("{top} → j {down} → G {bottom} → gg {again}"),
    );
}

async fn code_steps(r: &mut Run, cx: &mut AsyncApp) {
    let mut text = String::from("fn f() {\nlet a = 1;\n}\n");
    text.extend((0..60).map(|i| format!("// {i}\n")));
    let _ = std::fs::write(r.vault.join("Code/indent.rs"), &text);
    r.d.act(cx, |ws, window, cx| {
        ws.open_code_as("Code/indent.rs", None, LinkOptions { keep: true, ..Default::default() }, false, false, window, cx)
    });
    let code_of =
        |ws: &crate::workspace::PaneWorkspace, app: &App| ws.active_pane().and_then(|id| ws.code(&id)).and_then(|c| c.read(app).editor());
    r.d.until(3000, cx, |cx| r.d.read(cx, |ws, app| code_of(ws, app).is_some_and(|e| e.read(app).text_for_test().starts_with("fn f()"))))
        .await;
    let Some(code) = r.d.read(cx, code_of) else {
        r.d.ok("code: the file opens", false, "none");
        return;
    };
    let handle = cx.update(|cx| code.read(cx).focus_handle(cx));
    focus(r, &handle, cx);
    r.d.frames(200, cx).await;
    typed(r, "gg=2j", cx).await;
    let indented = cx.update(|cx| code.read(cx).text_for_test());
    r.d.ok(
        "code: `=2j` indents by the brackets",
        indented.starts_with("fn f() {\n    let a = 1;\n}\n"),
        format!("{:?}", &indented[..indented.len().min(40)]),
    );
    // `G` is a jump; ⌃− goes back to where it came from.
    typed(r, "ggG", cx).await;
    let end = cx.update(|cx| code.read(cx).position());
    r.d.key(27, "-", CTRL);
    r.d.frames(150, cx).await;
    let back = cx.update(|cx| code.read(cx).position());
    r.d.ok("code: ⌃− goes back to where `G` jumped from", end.0 > 50 && back.0 == 1, format!("G {end:?} → ⌃− {back:?}"));
}

async fn chat_history_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let first = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    // Another chat the store knows (the check's long chat among them).
    let other =
        cx.update(|cx| pane.read(cx).hub().read(cx).service.summaries().iter().map(|s| s.id.clone()).find(|id| Some(id) != first.as_ref()));
    let (Some(_), Some(other)) = (first.clone(), other) else {
        r.d.ok("chat: back and forward between chats", false, format!("first chat {first:?}, no other"));
        return;
    };
    pane.update(cx, |p, cx| p.open_thread(Some(other.clone()), cx));
    r.d.until(3000, cx, |cx| cx.update(|cx| pane.read(cx).thread_id() == Some(other.as_str()))).await;
    r.d.frames(300, cx).await;
    let focus_handle = cx.update(|cx| pane.read(cx).focus_handle.clone());
    r.focus(pane, cx);
    focus(r, &focus_handle, cx);
    r.d.frames(100, cx).await;
    typed(r, "H", cx).await;
    r.d.frames(200, cx).await;
    let back = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    focus(r, &focus_handle, cx);
    typed(r, "L", cx).await;
    r.d.frames(200, cx).await;
    let forward = cx.update(|cx| pane.read(cx).thread_id().map(str::to_owned));
    pane.update(cx, |p, cx| p.open_thread(first.clone(), cx));
    r.d.frames(200, cx).await;
    r.d.ok(
        "chat: `H` goes back to the chat viewed before, `L` forward again",
        back == first && forward.as_deref() == Some(other.as_str()),
        format!("{first:?} → {other} → H {back:?} → L {forward:?}"),
    );
}

async fn closed_steps(r: &mut Run, cx: &mut AsyncApp) {
    let Some((_, editor)) = open_note(r, "Vim closed.md", "closed\n", cx).await else {
        r.d.ok("closed: a note opens", false, "none");
        return;
    };
    let _ = editor;
    let (w, _) = crate::checks::code::check::key_code('w').unwrap();
    r.d.key(w, "w", CMD);
    r.d.frames(300, cx).await;
    // Space d U from the pane that shows now.
    if let Some(id) = r.d.read(cx, |ws, _| ws.active_pane()) {
        r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    }
    r.d.frames(150, cx).await;
    r.d.key(SPACE, " ", 0);
    r.d.frames(80, cx).await;
    typed(r, "dU", cx).await;
    r.d.frames(300, cx).await;
    let scope =
        r.d.with_window(cx, |window, cx| {
            crate::tools::palette::current(window, cx).map(|p| {
                let commands = p.read(cx).commands.read(cx);
                (commands.scope(), commands.titles_for_test())
            })
        })
        .flatten();
    r.d.shot("vim-recently-closed", None, cx).await;
    enter(r, cx).await;
    r.d.frames(400, cx).await;
    let reopened = r.d.read(cx, |ws, app| ws.active_pane().and_then(|id| ws.note(&id)).and_then(|n| n.read(app).open_path()));
    r.d.ok(
        "closed: `Space d U` lists the closed tabs in the palette; ↵ reopens one",
        scope.as_ref().is_some_and(|(s, titles)| {
            *s == crate::tools::commands::Scope::Closed && titles.first().is_some_and(|t| t.contains("Vim closed"))
        }) && reopened == Some(r.vault.join("Vim closed.md")),
        format!("{scope:?} reopened {reopened:?}"),
    );
}

async fn pdf_reload_steps(r: &mut Run, cx: &mut AsyncApp) {
    let _ = std::fs::write(r.vault.join("VimReload.pdf"), crate::checks::pdf::check::fixture(false));
    let id =
        r.d.act(cx, |ws, window, cx| {
            ws.open_pdf("VimReload.pdf", None, LinkOptions { keep: true, background: false, side: false }, None, false, window, cx)
        })
        .flatten();
    let Some(pdf) = id.and_then(|id| r.d.read(cx, |ws, _| ws.pdf(&id))) else {
        r.d.ok("pdf: the PDF opens", false, "none");
        return;
    };
    let first = r.d.until(8000, cx, |cx| cx.update(|cx| pdf.read(cx).has_text_model_for_test())).await.is_some();
    // As the vault index's "changed on disk" does.
    pdf.update(cx, |p, cx| p.reload(cx));
    r.d.frames(100, cx).await;
    let again = r.d.until(8000, cx, |cx| cx.update(|cx| pdf.read(cx).is_ready() && pdf.read(cx).has_text_model_for_test())).await.is_some();
    // Visual mode needs the text model.
    let handle = cx.update(|cx| pdf.read(cx).focus_handle().clone());
    focus(r, &handle, cx);
    r.d.until(3000, cx, |cx| cx.update(|cx| pdf.read(cx).has_text(0))).await;
    typed(r, "v", cx).await;
    let visual = cx.update(|cx| pdf.read(cx).in_visual());
    esc(r, cx).await;
    r.d.ok(
        "pdf: a reloaded PDF gets its text model again (visual mode works)",
        first && again && visual,
        format!("first {first} after reload {again} visual {visual}"),
    );
}

async fn canvas_steps(r: &mut Run, cx: &mut AsyncApp) {
    let path = r.vault.join("Vim drawing.md");
    let _ = std::fs::write(&path, drawing::preview::new_document(&[], &[drawing::model::PageRecord::default_page()]));
    let id =
        r.d.act(cx, |ws, window, cx| ws.open_note(&path, None, LinkOptions { keep: true, ..Default::default() }, None, false, window, cx))
            .flatten();
    let Some(id) = id else {
        r.d.ok("canvas: a drawing opens", false, "none");
        return;
    };
    r.d.until(4000, cx, |cx| {
        r.d.read(cx, |ws, app| ws.applet_view(&id, app).is_some_and(|v| v.downcast::<crate::drawing::DrawingView>().is_ok()))
    })
    .await;
    let Some(view) = r.d.read(cx, |ws, app| ws.applet_view(&id, app)).and_then(|v| v.downcast::<crate::drawing::DrawingView>().ok()) else {
        r.d.ok("canvas: a drawing opens", false, "no drawing view");
        return;
    };
    let canvas = cx.update(|cx| view.read(cx).canvas.clone());
    let handle = cx.update(|cx| canvas.read(cx).focus_handle().clone());
    r.d.frames(400, cx).await;
    // A tap of Space: the leader, as in every pane.
    focus(r, &handle, cx);
    r.d.frames(100, cx).await;
    r.d.key(SPACE, " ", 0);
    r.d.frames(120, cx).await;
    let tapped = which_key(r, cx);
    let own = r.d.with_window(cx, |window, cx| crate::vim_layer::own_keys_for_test(window, cx)).unwrap_or(0);
    r.d.shot("vim-canvas-leader", None, cx).await;
    esc(r, cx).await;
    // Space held and dragged: pans, and opens nothing.
    focus(r, &handle, cx);
    let camera = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            let c = canvas.read(cx).editor.camera();
            (c.x, c.y)
        })
    };
    let before = camera(cx);
    let bounds = cx.update(|cx| canvas.read(cx).bounds);
    let start = bounds.center();
    let space = Keystroke::parse("space").unwrap();
    let send = |r: &Run, event: PlatformInput, cx: &mut AsyncApp| {
        r.d.with_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
        r.d.draw();
    };
    send(r, PlatformInput::KeyDown(KeyDownEvent { keystroke: space.clone(), is_held: false, prefer_character_input: false }), cx);
    r.d.frames(60, cx).await;
    send(
        r,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: start,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    for step in 1..=10 {
        let at = point(start.x + px(12. * step as f32), start.y + px(6. * step as f32));
        send(
            r,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
            cx,
        );
        r.d.frames(16, cx).await;
    }
    send(
        r,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(start.x + px(120.), start.y + px(60.)),
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
        cx,
    );
    send(r, PlatformInput::KeyUp(KeyUpEvent { keystroke: space }), cx);
    r.d.frames(150, cx).await;
    let after = camera(cx);
    let held = which_key(r, cx);
    r.d.ok(
        "canvas: a tapped Space opens the leader (with the Drawing's own keys); Space held and dragged pans and opens nothing",
        tapped == Some(("Space".into(), true)) && own > 5 && after != before && held.is_none(),
        format!("tap {tapped:?} own keys {own}; camera {before:?} → {after:?}, which-key {held:?}"),
    );
    // Its text field: `t`, a click, typing, Escape to normal mode, `x`.
    focus(r, &handle, cx);
    typed(r, "t", cx).await;
    send(
        r,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: start,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    send(
        r,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: start,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
        cx,
    );
    r.d.frames(200, cx).await;
    typed(r, "hello", cx).await;
    esc(r, cx).await;
    let mode = cx.update(|cx| canvas.read(cx).field.as_ref().and_then(|f| f.vim_mode()));
    typed(r, "0x", cx).await;
    let text = cx.update(|cx| canvas.read(cx).field.as_ref().map(|f| f.text().to_owned()));
    esc(r, cx).await;
    let finished = cx.update(|cx| canvas.read(cx).field.is_none());
    r.d.ok(
        "canvas: the Drawing's text field has normal mode (Esc, `0x`), a second Esc finishes",
        mode == Some(Mode::Normal) && text.as_deref() == Some("ello") && finished,
        format!("{mode:?} {text:?} finished {finished}"),
    );
}

/// `Space a s` on a page: a picture of the page joins the chat's composer.
async fn capture_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let page = r.vault.join("capture.html");
    let _ = std::fs::write(&page, "<!doctype html><title>Capture</title><body style='background:#fff'><h1>A page to picture</h1></body>");
    let url = format!("file://{}", page.display());
    r.d.act(cx, |ws, window, cx| ws.open_web(&url, browser_data::Transition::Typed, None, window, cx));
    let id = r.d.read(cx, |ws, _| ws.active_pane());
    let Some(browser) = id.and_then(|id| r.d.read(cx, |ws, _| ws.browser_for_test(&id))) else {
        r.d.ok("capture: a page opens", false, "none");
        return;
    };
    r.d.until(10000, cx, |cx| cx.update(|cx| browser.read(cx).has_loaded_page() && browser.read(cx).frame_pixels_for_test().is_some()))
        .await;
    r.d.frames(500, cx).await;
    let before = cx.update(|cx| pane.read(cx).draft_images_for_test());
    let page_focus = cx.update(|cx| browser.read(cx).page_focus_for_test());
    focus(r, &page_focus, cx);
    r.d.frames(150, cx).await;
    space(r, cx).await;
    typed(r, "as", cx).await;
    r.d.until(4000, cx, |cx| cx.update(|cx| pane.read(cx).draft_images_for_test()) > before).await;
    let after = cx.update(|cx| pane.read(cx).draft_images_for_test());
    r.d.ok("capture: `Space a s` on a page adds a picture of it to the chat", after == before + 1, format!("images {before} → {after}"));
    // The composer empty again for the steps after.
    cx.update(|cx| pane.update(cx, |pane, cx| pane.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx))));
}

/// Add to chat with no chat open: the chat joins the pane on the
/// documents' right as a tab; with none there, it splits.
pub(super) async fn chat_placement_steps(r: &mut Run, cx: &mut AsyncApp) {
    // A chat tab hidden behind another tab: Add to chat brings it up, with
    // no new split.
    let chat = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.pane(id).is_some_and(|p| p.kind == "chat")));
    if let Some(chat) = chat {
        r.d.act(cx, |ws, window, cx| ws.activate(&chat, true, window, cx));
        r.d.frames(150, cx).await;
        // A note in the chat's group, on top of it.
        let path = r.vault.join("Hides the chat.md");
        let _ = std::fs::write(&path, "hiding\n");
        let kept = LinkOptions { keep: true, background: false, side: false };
        r.d.act(cx, |ws, window, cx| ws.open_note(&path, None, kept, None, false, window, cx));
        r.d.frames(300, cx).await;
        let hidden = r.d.read(cx, |ws, _| ws.active_pane()) != Some(chat.clone());
        let groups_before = r.d.read(cx, |ws, _| ws.visible_group_count());
        r.d.with_window(cx, |window, cx| window.dispatch_action(Box::new(crate::host::AddToChat), cx));
        r.d.frames(400, cx).await;
        let groups_after = r.d.read(cx, |ws, _| ws.visible_group_count());
        let chats = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "chat")).count());
        let active = r.d.read(cx, |ws, _| ws.active_pane());
        r.d.ok(
            "placement: a chat tab hidden behind another comes up for Add to chat, with no new split",
            hidden && groups_after == groups_before && chats == 1 && active.as_deref() == Some(chat.as_str()),
            format!("hidden {hidden}; groups {groups_before} → {groups_after}; chats {chats}; active {active:?} want {chat}"),
        );
    }
    let chats =
        r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "chat")).collect::<Vec<_>>());
    for id in chats {
        r.d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    }
    r.d.frames(200, cx).await;
    let Some((_, editor)) = open_note(r, "Placement.md", "placement words\n", cx).await else {
        r.d.ok("placement: a note opens", false, "none");
        return;
    };
    let note_group = r.d.read(cx, |ws, _| ws.active_group());
    let right = r.d.read(cx, |ws, _| {
        note_group
            .as_deref()
            .and_then(|g| pane_layout::geometry::neighbor_group(&ws.layout_for_test(), g, pane_layout::geometry::Edge::Right))
    });
    let groups_before = r.d.read(cx, |ws, _| ws.visible_group_count());
    let _ = editor;
    r.d.with_window(cx, |window, cx| window.dispatch_action(Box::new(crate::host::AddToChat), cx));
    r.d.frames(400, cx).await;
    let chat = r.d.read(cx, |ws, _| ws.ordered_panes().into_iter().find(|id| ws.pane(id).is_some_and(|p| p.kind == "chat")));
    let chat_group = chat.as_deref().and_then(|id| r.d.read(cx, |ws, _| ws.layout_for_test().group_of(id).map(|g| g.id.clone())));
    let groups_after = r.d.read(cx, |ws, _| ws.visible_group_count());
    match right {
        Some(right) => r.d.ok(
            "placement: with no chat open, Add to chat opens one as a tab in the pane on the right, without a new split",
            chat_group.as_deref() == Some(right.as_str()) && groups_after == groups_before,
            format!("chat in {chat_group:?}, right {right}; groups {groups_before} → {groups_after}"),
        ),
        None => r.d.ok(
            "placement: with no chat open and nothing on the right, Add to chat splits",
            chat.is_some() && groups_after == groups_before + 1,
            format!("chat {chat:?}; groups {groups_before} → {groups_after}"),
        ),
    }
}
