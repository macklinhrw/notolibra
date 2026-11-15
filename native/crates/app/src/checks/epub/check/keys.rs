//! `NOTOLIBRA_EPUB_TEST=keys`: the Books library and the reader by keyboard
//! alone (`epub::books_keys`, `epub::panel_keys`), with real key events in
//! a hidden window: regular mode's arrows, ↵, ⇥, ⌘↑ and Esc, then Vim
//! mode's letters, `Space e` keys and `f` hints. Pictures: `keys-shelf`,
//! `keys-rail`, `keys-drawer`, `keys-settings` and `keys-hints`.

use super::library::SHELF;
use crate::capture::mac;
use crate::checks::epub::check::{BOOK, Check, Run};
use crate::epub::books::View;
use crate::epub::books_keys::Item;
use crate::epub::{BooksPane, SidebarTab};
use gpui_kit::*;
use std::path::Path;

/// A key as macOS sends it: its code, its characters and modifier flags.
fn press(run: &Run, key: &str) {
    let (name, flags) = match key.split_once('-') {
        Some(("cmd", name)) => (name, mac::CMD),
        Some(("shift", name)) => (name, mac::SHIFT),
        _ => (key, 0),
    };
    let (code, text): (u16, String) = match name {
        "left" => (123, "\u{F702}".into()),
        "right" => (124, "\u{F703}".into()),
        "down" => (125, "\u{F701}".into()),
        "up" => (126, "\u{F700}".into()),
        "home" => (115, "\u{F729}".into()),
        "end" => (119, "\u{F72B}".into()),
        "enter" => (36, "\r".into()),
        "tab" => (48, "\t".into()),
        "escape" => (53, "\u{1b}".into()),
        "space" => (49, " ".into()),
        "," => (43, ",".into()),
        "-" => (27, "-".into()),
        letter => {
            let ch = letter.chars().next().unwrap_or(' ');
            let code = match ch.to_ascii_lowercase() {
                'a' => 0,
                's' => 1,
                'd' => 2,
                'f' => 3,
                'h' => 4,
                'g' => 5,
                'z' => 6,
                'x' => 7,
                'c' => 8,
                'v' => 9,
                'b' => 11,
                'q' => 12,
                'w' => 13,
                'e' => 14,
                'r' => 15,
                'y' => 16,
                't' => 17,
                'o' => 31,
                'u' => 32,
                'i' => 34,
                'p' => 35,
                'l' => 37,
                'j' => 38,
                'k' => 40,
                'n' => 45,
                'm' => 46,
                _ => 49,
            };
            let text = if flags == mac::SHIFT { ch.to_ascii_uppercase() } else { ch };
            (code, text.to_string())
        }
    };
    mac::post_key_with(run.ns(), code, &text, flags);
    run.draw();
}

/// Presses keys one after another (`"space e ,"`), drawing between them.
async fn keys(run: &Run, cx: &mut AsyncApp, keys: &str) {
    for key in keys.split(' ') {
        press(run, key);
        run.frames(60, cx).await;
    }
    run.frames(120, cx).await;
}

fn books(run: &Run, cx: &mut AsyncApp) -> Option<Entity<BooksPane>> {
    cx.update(|cx| run.workspace.read(cx).first_books())
}

fn shelf<R>(run: &Run, cx: &mut AsyncApp, f: impl FnOnce(&BooksPane) -> R) -> Option<R> {
    let books = books(run, cx)?;
    Some(cx.update(|cx| f(books.read(cx))))
}

/// Gives the library the keys, as showing its tab does.
fn focus_books(run: &Run, cx: &mut AsyncApp) {
    let Some(books) = books(run, cx) else { return };
    let _ = run.window.update(cx, |_, window, cx| {
        let handle = books.read(cx).focus_handle();
        window.focus(&handle, cx);
    });
    run.draw();
}

fn focus_reader(run: &Run, cx: &mut AsyncApp) {
    run.act(cx, |reader, window, cx| window.focus(&reader.focus_handle(), cx));
    run.draw();
}

pub(super) async fn run(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    for path in SHELF {
        let target = vault.join(path);
        let _ = std::fs::create_dir_all(target.parent().unwrap());
        let _ = std::fs::copy(vault.join(BOOK), target);
    }
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_books(None, window, cx);
    });
    run.workspace_act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < 15000 && shelf(run, cx, |b| b.folders().len()).unwrap_or(0) < 6 {
        run.frames(50, cx).await;
    }
    run.frames(800, cx).await;
    focus_books(run, cx);
    let cursor = |run: &Run, cx: &mut AsyncApp| shelf(run, cx, |b| b.cursor_for_test()).unwrap_or((None, false, None));
    let view = |run: &Run, cx: &mut AsyncApp| shelf(run, cx, |b| b.view().clone()).unwrap_or(View::Home);

    // ---- regular mode: the shelf ----
    // Home: the two top folders as tiles, then the book outside them.
    keys(run, cx, "down").await;
    let first = cursor(run, cx).0;
    keys(run, cx, "right").await;
    let second = cursor(run, cx).0;
    keys(run, cx, "down").await;
    let below = cursor(run, cx).0;
    check.ok(
        "keys: ↓ puts the cursor on the shelf's first item, → the next, ↓ the row below",
        first == Some(Item::Folder("Books/Fiction".into()))
            && second == Some(Item::Folder("Books/Philosophy".into()))
            && below == Some(Item::Book(BOOK.into())),
        format!("{first:?} {second:?} {below:?}"),
    );
    run.shot("keys-shelf");
    keys(run, cx, "up left enter").await;
    let opened = view(run, cx);
    keys(run, cx, "cmd-up").await;
    let (up, back_on) = (view(run, cx), cursor(run, cx).0);
    check.ok(
        "keys: ↵ opens a folder's tile, ⌘↑ goes back up with the cursor on it",
        opened == View::Folder("Books/Fiction".into()) && up == View::Home && back_on == Some(Item::Folder("Books/Fiction".into())),
        format!("{opened:?} {up:?} {back_on:?}"),
    );

    // ---- the folders sidebar ----
    keys(run, cx, "tab").await;
    let on_rail = cursor(run, cx);
    // Home, Continue reading, Recently added, then Fiction (unfolded when
    // it was opened): ← folds it, → unfolds it.
    keys(run, cx, "down down down left").await;
    let folded = shelf(run, cx, |b| b.tree_rows()).unwrap_or_default();
    keys(run, cx, "right").await;
    let unfolded = shelf(run, cx, |b| b.tree_rows()).unwrap_or_default();
    keys(run, cx, "down enter").await;
    let went = view(run, cx);
    run.shot("keys-rail");
    keys(run, cx, "escape").await;
    let left_rail = cursor(run, cx).1;
    check.ok(
        "keys: ⇥ moves to the folders, → unfolds one, ↵ opens a folder, Esc goes back to the shelf",
        on_rail.1
            && !folded.contains(&"Books/Fiction/0A-Current".to_owned())
            && unfolded.contains(&"Books/Fiction/0A-Current".to_owned())
            && went == View::Folder("Books/Fiction/0A-Current".into())
            && !left_rail,
        format!("{on_rail:?} {folded:?} {unfolded:?} {went:?} {left_rail}"),
    );

    // ---- open a book from the shelf ----
    keys(run, cx, "cmd-up cmd-up").await;
    keys(run, cx, "end").await;
    let last = cursor(run, cx).0;
    keys(run, cx, "enter").await;
    let opened = run.until(cx, 8000, |reader| reader.current().is_some()).await;
    check.ok("keys: End goes to the last book and ↵ opens it", matches!(last, Some(Item::Book(_))) && opened, format!("{last:?} {opened}"));
    if !opened {
        return;
    }
    run.frames(500, cx).await;
    focus_reader(run, cx);

    // ---- regular mode: the reader's drawer and settings ----
    keys(run, cx, "tab").await;
    let (drawer, at) = (run.read(cx, |r, _| r.sidebar()).flatten(), run.read(cx, |r, _| r.panel_cursors_for_test().0).flatten());
    let before = run.page(cx);
    keys(run, cx, "down").await;
    let moved = run.read(cx, |r, _| r.panel_cursors_for_test().0).flatten();
    let still = run.page(cx);
    run.shot("keys-drawer");
    keys(run, cx, "right").await;
    let tab = run.read(cx, |r, _| r.sidebar()).flatten();
    // Back to the contents (the cursor on the chapter read), the next one.
    keys(run, cx, "left down enter").await;
    let closed = run.read(cx, |r, _| r.sidebar()).flatten().is_none();
    let jumped = run.until(cx, 3000, |r| r.current().is_some_and(|s| s.place.section != before.0 || s.info.start != before.3)).await;
    check.ok(
        "keys: ⇥ opens the contents with a cursor, ↓ moves it (not the page), → the next tab, ↵ goes to the chapter",
        drawer == Some(SidebarTab::Contents)
            && at.is_some()
            && moved.is_some_and(|m| Some(m) > at)
            && still == before
            && tab == Some(SidebarTab::Bookmarks)
            && closed
            && jumped,
        format!("{drawer:?} {at:?} {moved:?} {still:?}/{before:?} {tab:?} {closed} {jumped}"),
    );

    keys(run, cx, "cmd-d").await;
    let marked = run.until(cx, 3000, |r| !r.bookmarks().is_empty()).await;
    check.ok("keys: ⌘D bookmarks the page", marked, "no bookmark");

    // ---- Vim mode ----
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    run.frames(200, cx).await;
    focus_reader(run, cx);
    keys(run, cx, "space e ,").await;
    let open = run.read(cx, |r, _| r.settings_open).unwrap_or(false);
    let size = run.read(cx, |r, _| r.text_size_for_test()).unwrap_or(0);
    keys(run, cx, "l").await;
    let larger = run.read(cx, |r, _| r.text_size_for_test()).unwrap_or(0);
    keys(run, cx, "j").await;
    let next = run.read(cx, |r, _| r.panel_cursors_for_test().1).flatten();
    run.shot("keys-settings");
    keys(run, cx, "escape").await;
    let shut = !run.read(cx, |r, _| r.settings_open).unwrap_or(true);
    run.act(cx, |r, _, cx| r.reset_preferences(cx));
    check.ok(
        "keys (Vim): Space e , opens the settings, l makes the text larger, j the next setting, Esc closes",
        open && larger == size + 1 && next.is_some_and(|s| format!("{s:?}") == "Theme") && shut,
        format!("{open} {size}→{larger} {next:?} {shut}"),
    );

    keys(run, cx, "space e n").await;
    let notes = run.read(cx, |r, _| r.sidebar()).flatten();
    keys(run, cx, "h").await;
    let bookmarks = run.read(cx, |r, _| r.sidebar()).flatten();
    let rows = run.read(cx, |r, _| r.bookmarks().len()).unwrap_or(0);
    keys(run, cx, "shift-d").await;
    let removed = run.until(cx, 3000, |r| r.bookmarks().len() + 1 == rows).await;
    keys(run, cx, "tab").await;
    let closed = run.read(cx, |r, _| r.sidebar()).flatten().is_none();
    check.ok(
        "keys (Vim): Space e n opens the notes, h the bookmarks, D removes the bookmark, ⇥ closes",
        notes == Some(SidebarTab::Notes) && bookmarks == Some(SidebarTab::Bookmarks) && rows == 1 && removed && closed,
        format!("{notes:?} {bookmarks:?} {rows} {removed} {closed}"),
    );

    keys(run, cx, "f").await;
    let hints = run.read(cx, |r, _| r.hints_for_test()).flatten().unwrap_or_default();
    run.shot("keys-hints");
    keys(run, cx, "escape").await;
    let gone = run.read(cx, |r, _| r.hints_for_test()).flatten().is_none();
    check.ok(
        "keys (Vim): f labels the reader's controls, Esc takes them away",
        hints.len() >= 4 && gone,
        format!("{} hints, gone {gone}", hints.len()),
    );

    // ---- Vim mode: the library ----
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_books(None, window, cx);
    });
    run.frames(300, cx).await;
    focus_books(run, cx);
    keys(run, cx, "g g").await;
    let top = cursor(run, cx).0;
    keys(run, cx, "l").await;
    let right = cursor(run, cx).0;
    keys(run, cx, "f").await;
    let labels = shelf(run, cx, |b| b.hints_for_test()).flatten().unwrap_or_default();
    keys(run, cx, "escape").await;
    keys(run, cx, "space e l").await;
    let list = shelf(run, cx, |b| b.cards().len()).unwrap_or(0);
    check.ok(
        "keys (Vim): gg and l move on the shelf, f labels its controls, Space e l switches the layout",
        top.is_some() && right.is_some() && top != right && labels.len() >= 5 && list > 0,
        format!("{top:?} {right:?} {} hints", labels.len()),
    );
    keys(run, cx, "space e l").await;
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
}
