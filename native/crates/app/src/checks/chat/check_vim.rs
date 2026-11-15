//! Vim mode in the text editors (`NOTOLIBRA_CHAT_TEST=vim`; docs/keymaps.md
//! → Vim mode in editors), through real key events in the hidden window,
//! with the chat check's scratch vault, store and fake providers and its
//! in-process clipboard:
//!
//! - regular mode first: the composer types as before, with no engine;
//! - Vim mode on: the chat composer starts in insert, `hello world<Esc>0dw`
//!   leaves `world` in normal mode, the footer shows `NORMAL` and `d2`
//!   pending, and Escape with nothing pending returns focus to the chat;
//! - a note starts in normal mode: `ihello <Esc>0dw`, `wve` (visual), `d`
//!   and `u`, a mouse-free `/gam<CR>` search through the prompt, `:s///`,
//!   `:w`, and a second Escape focusing the note pane;
//! - a code file: `ihello <Esc>0dw`, `jdd`, `u`, `yyp`, the status bar's
//!   badge, `/return<CR>`, and `:set relativenumber`'s message;
//! - the app's Vim layer (stage 3a, `crate::vim_layer`): Space opens
//!   which-key at once, an unbound key cancels it with a message,
//!   `Space w v` splits, ⌃W h and ⌃W l move focus, ⌃L from a note's
//!   normal mode moves focus, `gt` switches tabs, a second Escape in Code
//!   focuses the Code pane and `i` goes back, `:split` from a pane splits,
//!   `?` lists the keys for the pane, and Space in insert mode types a
//!   space;
//! - Vim mode off again: the composer types `x` as before, and Space, ⌃W
//!   and `x` on a pane do nothing new.

use crate::checks::chat::check::*;
use crate::host::LinkOptions;
#[allow(unused_imports)]
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;

#[path = "check_vim_applets.rs"]
mod applets;
#[path = "check_vim_final.rs"]
mod final_steps;
use editor_core::vim::Mode;

const ESCAPE: u16 = 53;
const RETURN: u16 = 36;
const SPACE: u16 = 49;
use crate::checks::code::check::CTRL;

async fn space(r: &Run, cx: &mut AsyncApp) {
    r.d.key(SPACE, " ", 0);
    r.d.frames(80, cx).await;
}

/// ⌃ and a letter (⌃W, ⌃L).
async fn ctrl(r: &Run, letter: char, cx: &mut AsyncApp) {
    let (code, _) = crate::checks::code::check::key_code(letter).unwrap();
    r.d.key(code, &letter.to_string(), CTRL);
    r.d.frames(80, cx).await;
}

fn groups(r: &Run, cx: &mut AsyncApp) -> usize {
    r.d.read(cx, |ws, _| ws.layout_for_test().visible_groups().len())
}

fn active_group(r: &Run, cx: &mut AsyncApp) -> Option<String> {
    r.d.read(cx, |ws, _| ws.active_group())
}

fn which_key(r: &Run, cx: &mut AsyncApp) -> Option<(String, bool)> {
    r.d.with_window(cx, |window, cx| crate::vim_layer::which_key_for_test(window, cx)).flatten()
}

async fn esc(r: &Run, cx: &mut AsyncApp) {
    r.d.key(ESCAPE, "\u{1b}", 0);
    r.d.frames(80, cx).await;
}

async fn enter(r: &Run, cx: &mut AsyncApp) {
    r.d.key(RETURN, "\r", 0);
    r.d.frames(80, cx).await;
}

async fn typed(r: &Run, text: &str, cx: &mut AsyncApp) {
    r.d.type_text(text);
    r.d.frames(120, cx).await;
}

fn focused(r: &Run, handle: &FocusHandle, cx: &mut AsyncApp) -> bool {
    r.d.with_window(cx, |window, _| handle.is_focused(window)).unwrap_or(false)
}

fn focus(r: &Run, handle: &FocusHandle, cx: &mut AsyncApp) {
    r.d.with_window(cx, |window, cx| window.focus(handle, cx));
    r.d.draw();
}

pub async fn vim_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    let composer = cx.update(|cx| pane.read(cx).composer.clone());
    let composer_focus = cx.update(|cx| composer.read(cx).focus_handle(cx));
    let pane_focus = cx.update(|cx| pane.read(cx).focus_handle.clone());
    let clear = |cx: &mut AsyncApp| composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
    let mode = |cx: &mut AsyncApp| cx.update(|cx| composer.read(cx).vim_mode_for_test());

    // ---- regular mode: nothing changes ----
    r.focus(pane, cx);
    typed(r, "plain words", cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok(
        "regular mode: the composer types as before, with no engine",
        text == "plain words" && mode(cx).is_none(),
        format!("{text:?} {:?}", mode(cx)),
    );
    clear(cx);

    // ---- the chat composer ----
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    r.d.frames(200, cx).await;
    r.d.ok("Vim mode: the chat composer starts in insert", mode(cx) == Some(Mode::Insert), format!("{:?}", mode(cx)));
    r.focus(pane, cx);
    typed(r, "hello world", cx).await;
    esc(r, cx).await;
    let after_esc = mode(cx);
    typed(r, "0dw", cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok(
        "composer: hello world<Esc>0dw leaves `world` in normal mode",
        text == "world" && after_esc == Some(Mode::Normal) && mode(cx) == Some(Mode::Normal),
        format!("{text:?} {after_esc:?} {:?}", mode(cx)),
    );
    typed(r, "d2", cx).await;
    let badge = cx.update(|cx| composer.read(cx).vim_badge().map(|(_, pending)| pending));
    r.d.ok("composer: the footer shows the pending keys (`d2`)", badge.as_deref() == Some("d2"), format!("{badge:?}"));
    r.d.shot("vim-composer-pending", r.bounds(pane, cx), cx).await;
    esc(r, cx).await;
    let still = focused(r, &composer_focus, cx) && r.composer_text(pane, cx) == "world";
    esc(r, cx).await;
    let left = !focused(r, &composer_focus, cx) && focused(r, &pane_focus, cx);
    r.d.ok("composer: Escape cancels `d2`, a second Escape returns focus to the chat", still && left, format!("still {still} left {left}"));
    // A letter in normal mode is a command, not text.
    focus(r, &composer_focus, cx);
    typed(r, "x", cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok("composer: `x` in normal mode deletes rather than types", text == "orld", format!("{text:?}"));
    clear(cx);

    // ---- a note ----
    let note_path = r.vault.join("Vim note.md");
    let _ = std::fs::write(&note_path, "alpha beta gamma\n");
    r.d.act(cx, |ws, window, cx| ws.open_note(&note_path, None, LinkOptions::default(), None, false, window, cx));
    r.d.until(3000, cx, |cx| r.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)).is_some())).await;
    let note = r.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)));
    let Some(note) = note else {
        r.d.ok("a note opens", false, "no note pane");
        return;
    };
    r.d.until(3000, cx, |cx| cx.update(|cx| note.read(cx).editor().read(cx).text() == "alpha beta gamma\n")).await;
    let editor = cx.update(|cx| note.read(cx).editor());
    let editor_focus = cx.update(|cx| editor.read(cx).focus_handle(cx));
    let note_focus = cx.update(|cx| note.read(cx).focus_handle(cx));
    let text = |cx: &mut AsyncApp| cx.update(|cx| editor.read(cx).text().to_owned());
    let nmode = |cx: &mut AsyncApp| cx.update(|cx| editor.read(cx).vim_mode_for_test());
    focus(r, &editor_focus, cx);
    r.d.frames(150, cx).await;
    r.d.ok("note: a new editor starts in normal mode", nmode(cx) == Some(Mode::Normal), format!("{:?}", nmode(cx)));
    typed(r, "ihello ", cx).await;
    esc(r, cx).await;
    let t1 = text(cx);
    typed(r, "0dw", cx).await;
    let t2 = text(cx);
    r.d.ok(
        "note: ihello <Esc>0dw",
        t1 == "hello alpha beta gamma\n" && t2 == "alpha beta gamma\n" && nmode(cx) == Some(Mode::Normal),
        format!("{t1:?} {t2:?} {:?}", nmode(cx)),
    );
    typed(r, "wve", cx).await;
    let visual = nmode(cx);
    let selected = cx.update(|cx| editor.read(cx).selection_for_test());
    r.d.shot("vim-note-visual", None, cx).await;
    typed(r, "d", cx).await;
    let t3 = text(cx);
    typed(r, "u", cx).await;
    let t4 = text(cx);
    r.d.ok(
        "note: wve selects `beta` in visual mode; d deletes it, u brings it back",
        visual == Some(Mode::Visual) && selected == (6, 10) && t3 == "alpha  gamma\n" && t4 == "alpha beta gamma\n",
        format!("{visual:?} {selected:?} {t3:?} {t4:?}"),
    );
    // `/` opens the prompt; the pattern typed there never reaches the note.
    typed(r, "0/", cx).await;
    let prompt = cx.update(|cx| editor.read(cx).vim_prompt_for_test());
    let prompt_focused =
        prompt.as_ref().is_some_and(|p| r.d.with_window(cx, |window, cx| p.read(cx).is_focused(window, cx)).unwrap_or(false));
    typed(r, "gam", cx).await;
    r.d.shot("vim-note-prompt", None, cx).await;
    enter(r, cx).await;
    let head = cx.update(|cx| editor.read(cx).selection_for_test());
    let closed = cx.update(|cx| !editor.read(cx).vim_prompt_open_for_test()) && focused(r, &editor_focus, cx);
    r.d.ok(
        "note: `/gam<CR>` searches through a focused prompt",
        prompt_focused && closed && head == (11, 11) && text(cx) == "alpha beta gamma\n",
        format!("prompt {prompt_focused} closed {closed} {head:?} {:?}", text(cx)),
    );
    typed(r, ":s/alpha/omega/", cx).await;
    enter(r, cx).await;
    let t5 = text(cx);
    r.d.ok("note: `:s/alpha/omega/`", t5 == "omega beta gamma\n", format!("{t5:?}"));
    typed(r, ":w", cx).await;
    enter(r, cx).await;
    let message = cx.update(|cx| editor.read(cx).vim_message_for_test());
    let saved = r.d.until(3000, cx, |_| std::fs::read_to_string(&note_path).ok().as_deref() == Some("omega beta gamma\n")).await.is_some();
    r.d.ok("note: `:w` saves the note", saved && message.is_none(), format!("saved {saved} {message:?}"));
    esc(r, cx).await;
    let left = !focused(r, &editor_focus, cx) && focused(r, &note_focus, cx);
    r.d.ok("note: Escape in normal mode returns focus to the note pane", left, format!("{left}"));

    // ---- a code file ----
    let _ = std::fs::create_dir_all(r.vault.join("Code"));
    let _ = std::fs::write(r.vault.join("Code/vim.py"), "def f():\n    return 1\n");
    r.d.act(cx, |ws, window, cx| ws.open_code_as("Code/vim.py", None, LinkOptions::default(), false, false, window, cx));
    let code_editor_of =
        |ws: &crate::workspace::PaneWorkspace, app: &App| ws.active_pane().and_then(|id| ws.code(&id)).and_then(|c| c.read(app).editor());
    r.d.until(3000, cx, |cx| r.d.read(cx, |ws, app| code_editor_of(ws, app).is_some())).await;
    let code_editor = r.d.read(cx, code_editor_of);
    let Some(code_editor) = code_editor else {
        r.d.ok("a code file opens", false, "no code editor");
        return;
    };
    let code_focus = cx.update(|cx| code_editor.read(cx).focus_handle(cx));
    let ctext = |cx: &mut AsyncApp| cx.update(|cx| code_editor.read(cx).text_for_test());
    let cmode = |cx: &mut AsyncApp| cx.update(|cx| code_editor.read(cx).vim_mode_for_test());
    focus(r, &code_focus, cx);
    r.d.frames(200, cx).await;
    let start = cmode(cx);
    typed(r, "ihello ", cx).await;
    esc(r, cx).await;
    let c1 = ctext(cx);
    typed(r, "0dw", cx).await;
    let c2 = ctext(cx);
    r.d.ok(
        "code: starts in normal mode; ihello <Esc>0dw",
        start == Some(Mode::Normal) && c1 == "hello def f():\n    return 1\n" && c2 == "def f():\n    return 1\n",
        format!("{start:?} {c1:?} {c2:?}"),
    );
    typed(r, "jdd", cx).await;
    let c3 = ctext(cx);
    typed(r, "u", cx).await;
    let c4 = ctext(cx);
    typed(r, "ggyyp", cx).await;
    let c5 = ctext(cx);
    let badge = cx.update(|cx| code_editor.read(cx).vim_badge().is_some());
    r.d.ok(
        "code: jdd, u, yyp; the status bar has the badge",
        c3 == "def f():\n"
            && c4 == "def f():\n    return 1\n"
            && c5 == "def f():\ndef f():\n    return 1\n"
            && badge
            && cmode(cx) == Some(Mode::Normal),
        format!("{c3:?} {c4:?} {c5:?} badge {badge}"),
    );
    typed(r, "gg/return", cx).await;
    let prompt = cx.update(|cx| code_editor.read(cx).vim_prompt_for_test()).is_some();
    enter(r, cx).await;
    let head = cx.update(|cx| code_editor.read(cx).position());
    typed(r, ":set relativenumber", cx).await;
    enter(r, cx).await;
    let message = cx.update(|cx| code_editor.read(cx).vim_message_for_test());
    r.d.ok(
        "code: `/return<CR>` through the prompt; `:set relativenumber` says what is supported",
        prompt && head.0 == 3 && head.1 == 5 && message.as_deref().is_some_and(|m| m.contains("'number' works")),
        format!("prompt {prompt} {head:?} {message:?}"),
    );
    r.d.shot("vim-code", None, cx).await;
    let copied = crate::app_clipboard::test_copied().len();
    r.d.ok("yanks went to the in-process clipboard, not the system's", copied > 0, format!("{copied} copies"));

    layer_steps(r, &note_path, &code_editor, cx).await;
    // Stage 3b: the applets' keys (`check_vim_applets.rs`).
    applets::applet_steps(r, pane, cx).await;
    // The third pass: host requests, line commands, history, canvases.
    final_steps::final_steps(r, pane, cx).await;

    // ---- Vim mode off: as before ----
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    r.d.frames(150, cx).await;
    r.focus(pane, cx);
    typed(r, "x", cx).await;
    let text = r.composer_text(pane, cx);
    r.d.ok(
        "Vim mode off: the composer types `x` again, with no engine",
        text == "x" && mode(cx).is_none(),
        format!("{text:?} {:?}", mode(cx)),
    );
    clear(cx);
    // A pane takes no Vim keys in regular mode: no which-key, no split, no close.
    let note_focus =
        r.d.read(cx, |ws, app| ws.ordered_panes().into_iter().find_map(|id| ws.note(&id)).map(|n| n.read(app).focus_handle(app)));
    let Some(note_focus) = note_focus else {
        r.d.ok("regular mode: a note pane", false, "none");
        return;
    };
    focus(r, &note_focus, cx);
    let (before, tabs) = (groups(r, cx), r.d.read(cx, |ws, _| ws.layout_for_test().panels.len()));
    space(r, cx).await;
    let popup = which_key(r, cx);
    ctrl(r, 'w', cx).await;
    typed(r, "vx", cx).await;
    let (after, tabs_after) = (groups(r, cx), r.d.read(cx, |ws, _| ws.layout_for_test().panels.len()));
    r.d.ok(
        "regular mode: Space, ⌃W v and `x` on a pane do nothing new",
        popup.is_none() && before == after && tabs == tabs_after,
        format!("which-key {popup:?} groups {before}→{after} tabs {tabs}→{tabs_after}"),
    );
    applets::regular_steps(r, cx).await;
    // Last of all: it closes every chat.
    final_steps::chat_placement_steps(r, cx).await;
}

/// The app's Vim layer (stage 3a): leader and which-key, ⌃W and ⌃hjkl,
/// tabs, the pane's Escape, `:` and `?`, with Vim mode on.
async fn layer_steps(r: &mut Run, note_path: &std::path::Path, code_editor: &Entity<crate::code::CodeEditor>, cx: &mut AsyncApp) {
    // The note again, in a tab of its own beside the code file's.
    let kept = LinkOptions { keep: true, background: false, side: false };
    r.d.act(cx, |ws, window, cx| ws.open_note(note_path, None, kept, None, false, window, cx));
    r.d.until(3000, cx, |cx| r.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id)).is_some())).await;
    let found = r.d.read(cx, |ws, _| ws.active_pane().and_then(|id| ws.note(&id).map(|n| (id, n))));
    let Some((id, note)) = found else {
        r.d.ok("layer: the note's tab", false, "no tab");
        return;
    };
    let editor = cx.update(|cx| note.read(cx).editor());
    let note_focus = cx.update(|cx| note.read(cx).focus_handle(cx));
    let editor_focus = cx.update(|cx| editor.read(cx).focus_handle(cx));
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    focus(r, &note_focus, cx);
    r.d.frames(120, cx).await;

    // Space: which-key at once; an unbound key cancels it with a message.
    space(r, cx).await;
    let open = which_key(r, cx);
    r.d.shot("vim-which-key", None, cx).await;
    typed(r, "z", cx).await;
    let closed = which_key(r, cx);
    let message = r.d.with_window(cx, |window, cx| crate::vim_layer::message_for_test(window, cx)).flatten();
    r.d.ok(
        "layer: Space opens which-key at once; an unbound key cancels it with a message",
        open == Some(("Space".into(), true)) && closed.is_none() && message.as_deref().is_some_and(|m| m.contains("Space z")),
        format!("{open:?} {closed:?} {message:?}"),
    );
    space(r, cx).await;
    esc(r, cx).await;
    r.d.ok("layer: Escape closes which-key", which_key(r, cx).is_none(), format!("{:?}", which_key(r, cx)));

    // Settings opened and closed (by mistake, Macklin): focus was left on its
    // gone search field and Vim mode went silent. The next key now finds the
    // active pane.
    r.d.with_window(cx, |window, cx| crate::settings_dialog::open_in(window, cx));
    r.d.frames(200, cx).await;
    esc(r, cx).await;
    r.d.frames(200, cx).await;
    let open = r.d.with_window(cx, |window, cx| crate::settings_dialog::dialog_in(window, cx).is_some()).unwrap_or(true);
    space(r, cx).await;
    let popup = which_key(r, cx);
    esc(r, cx).await;
    r.d.ok(
        "layer: after Settings opens and closes, Space still opens which-key",
        !open && popup.is_some(),
        format!("settings open {open}; which-key {popup:?}"),
    );

    // Space w v splits; ⌃W h and ⌃W l move focus. (Documents in one wide
    // group first: the chat check's window has narrow ones.)
    let saved = r.d.read(cx, |ws, _| ws.layout_for_test());
    r.d.act(cx, |ws, window, cx| ws.reset_layout(window, cx));
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    focus(r, &note_focus, cx);
    r.d.frames(200, cx).await;
    let (before, left) = (groups(r, cx), active_group(r, cx));
    space(r, cx).await;
    typed(r, "wv", cx).await;
    r.d.frames(200, cx).await;
    let (after, right) = (groups(r, cx), active_group(r, cx));
    r.d.ok(
        "layer: Space w v splits the pane",
        after == before + 1 && right.is_some() && right != left,
        format!("groups {before}→{after}, active {left:?}→{right:?}"),
    );
    ctrl(r, 'w', cx).await;
    typed(r, "h", cx).await;
    let at_h = active_group(r, cx);
    ctrl(r, 'w', cx).await;
    typed(r, "l", cx).await;
    let at_l = active_group(r, cx);
    r.d.ok(
        "layer: ⌃W h and ⌃W l move focus between panes",
        at_h == left && at_l == right,
        format!("⌃W h {at_h:?} ⌃W l {at_l:?}, want {left:?} then {right:?}"),
    );

    // ⌃L from a note's normal mode (the engine passes it to the app).
    ctrl(r, 'w', cx).await;
    typed(r, "h", cx).await;
    focus(r, &editor_focus, cx);
    r.d.frames(120, cx).await;
    let text_before = cx.update(|cx| editor.read(cx).text().to_owned());
    let normal = cx.update(|cx| editor.read(cx).vim_mode_for_test()) == Some(Mode::Normal);
    ctrl(r, 'l', cx).await;
    let moved = active_group(r, cx);
    let text_after = cx.update(|cx| editor.read(cx).text().to_owned());
    r.d.ok(
        "layer: ⌃L from a note's normal mode focuses the pane to the right",
        normal && moved == right && !focused(r, &editor_focus, cx) && text_before == text_after,
        format!("normal {normal} active {moved:?} (want {right:?})"),
    );

    // gt: the next tab of the note's group.
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    focus(r, &editor_focus, cx);
    r.d.frames(120, cx).await;
    let tabs = r.d.read(cx, |ws, _| ws.active_group().and_then(|g| ws.layout_for_test().group(&g).map(|g| g.views.len())).unwrap_or(0));
    let first = r.d.read(cx, |ws, _| ws.active_pane());
    typed(r, "gt", cx).await;
    r.d.frames(150, cx).await;
    let next = r.d.read(cx, |ws, _| ws.active_pane());
    r.d.ok(
        "layer: gt from a note's normal mode shows the next tab",
        tabs >= 2 && next.is_some() && next != first,
        format!("{tabs} tabs, {first:?}→{next:?}"),
    );

    // Space l: the tab viewed before (back to the note), and again; Space j
    // the next tab, as gt.
    space(r, cx).await;
    typed(r, "l", cx).await;
    r.d.frames(150, cx).await;
    let back = r.d.read(cx, |ws, _| ws.active_pane());
    space(r, cx).await;
    typed(r, "l", cx).await;
    r.d.frames(150, cx).await;
    let again = r.d.read(cx, |ws, _| ws.active_pane());
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    focus(r, &editor_focus, cx);
    r.d.frames(120, cx).await;
    space(r, cx).await;
    typed(r, "j", cx).await;
    r.d.frames(150, cx).await;
    let j = r.d.read(cx, |ws, _| ws.active_pane());
    r.d.ok(
        "layer: Space l flips to the tab viewed before and back; Space j shows the next tab",
        back == first && again == next && j == next,
        format!("{first:?} → gt {next:?} → Space l {back:?} → Space l {again:?}; Space j {j:?}"),
    );

    // Code: the second Escape focuses the Code pane, `i` goes back.
    let code_pane = r.d.read(cx, |ws, app| {
        ws.ordered_panes().into_iter().find_map(|id| {
            ws.code(&id).filter(|c| c.read(app).editor().is_some_and(|e| e.entity_id() == code_editor.entity_id())).map(|c| (id, c))
        })
    });
    let Some((code_id, code_pane)) = code_pane else {
        r.d.ok("layer: the code tab", false, "none");
        return;
    };
    r.d.act(cx, |ws, window, cx| ws.activate(&code_id, true, window, cx));
    let code_focus = cx.update(|cx| code_editor.read(cx).focus_handle(cx));
    let pane_focus = cx.update(|cx| code_pane.read(cx).pane_focus_for_test());
    focus(r, &code_focus, cx);
    r.d.frames(120, cx).await;
    esc(r, cx).await;
    let on_pane = focused(r, &pane_focus, cx) && !focused(r, &code_focus, cx);
    r.d.shot("vim-code-pane", None, cx).await;
    typed(r, "i", cx).await;
    let back = focused(r, &code_focus, cx);
    r.d.ok("layer: a second Escape in Code focuses the Code pane; `i` goes back", on_pane && back, format!("pane {on_pane} back {back}"));

    // `:split` from the pane.
    focus(r, &pane_focus, cx);
    let before = groups(r, cx);
    typed(r, ":", cx).await;
    let prompt = r.d.with_window(cx, |window, cx| crate::vim_layer::prompt_for_test(window, cx)).flatten();
    let prompt_focused =
        prompt.as_ref().is_some_and(|p| r.d.with_window(cx, |window, cx| p.read(cx).is_focused(window, cx)).unwrap_or(false));
    typed(r, "split", cx).await;
    r.d.shot("vim-command-line", None, cx).await;
    enter(r, cx).await;
    r.d.frames(200, cx).await;
    let after = groups(r, cx);
    let closed = r.d.with_window(cx, |window, cx| crate::vim_layer::prompt_for_test(window, cx)).flatten().is_none();
    r.d.ok(
        "layer: `:split` from a pane runs Split down",
        prompt_focused && closed && after == before + 1,
        format!("prompt {prompt_focused} closed {closed} groups {before}→{after}"),
    );
    focus(r, &pane_focus, cx);
    r.d.frames(80, cx).await;
    typed(r, ":frobnicate", cx).await;
    enter(r, cx).await;
    let message = r.d.with_window(cx, |window, cx| crate::vim_layer::message_for_test(window, cx)).flatten();
    r.d.ok(
        "layer: an unknown `:` command says what is supported",
        message.as_deref().is_some_and(|m| m.contains("E492") && m.contains(":split")),
        format!("{message:?}"),
    );

    // `?` on a pane: the keys for it, in Settings → Hotkeys.
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    focus(r, &note_focus, cx);
    r.d.frames(120, cx).await;
    typed(r, "?", cx).await;
    r.d.frames(300, cx).await;
    let here = r.d.with_window(cx, |window, cx| crate::settings_dialog::keys_here_for_test(window, cx)).flatten();
    let all = cx.update(|cx| crate::settings_dialog::hotkey_rows(crate::keymap::Mode::Vim, cx).len());
    r.d.shot("vim-keys-here", None, cx).await;
    r.d.with_window(cx, |window, cx| crate::settings_dialog::close_for_test(window, cx));
    r.d.ok("layer: `?` lists the keys for this pane", here.is_some_and(|n| n > 10 && n < all), format!("{here:?} of {all}"));

    // Space in insert mode types a space.
    r.d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    focus(r, &editor_focus, cx);
    r.d.frames(120, cx).await;
    let before = cx.update(|cx| editor.read(cx).text().to_owned());
    typed(r, "0i", cx).await;
    space(r, cx).await;
    let popup = which_key(r, cx);
    esc(r, cx).await;
    let after = cx.update(|cx| editor.read(cx).text().to_owned());
    typed(r, "u", cx).await;
    r.d.ok(
        "layer: Space in insert mode types a space",
        after == format!(" {before}") && popup.is_none(),
        format!("{before:?}→{after:?} which-key {popup:?}"),
    );
    // The arrangement as it was (the chat's group back in view).
    r.d.act(cx, |ws, window, cx| ws.restore_layout_for_test(saved, window, cx));
    r.d.frames(200, cx).await;
}
