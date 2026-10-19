//! The Terminal applet's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_TERMINAL_TEST=1`), in a hidden window whose shells start in a
//! scratch vault (`/tmp/notolibra-terminal-test-<pid>/Vault`), with copies
//! and opened links going to a log (`code::service::TEST_LOG`) instead of
//! the clipboard and the browser. The shells are `/bin/sh` (as the Electron
//! service's test runs one), except one login shell that checks the real
//! `$SHELL -l` starts there too.
//!
//! Through real key and pointer events it opens a terminal from a new
//! tab's launcher, runs commands and reads their output, checks the
//! environment, colours, resizing (`stty size`), selection and ⌘C, ⌘V,
//! ⌘K, a web link, scrollback, a second terminal, the shell's exit and
//! restart, and that closing a tab ends only its own shell. It measures
//! keystroke echo latency and throughput (`yes | head -n 1000000` and
//! `cat` of a 40 MB file) with the frame times meanwhile. Pictures go
//! beside the capture path (`native-terminal-<state>.png`).

use super::TerminalPane;
use crate::code::check::{CMD, CTRL, Driver, key_code, stats};
use crate::code::service;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-terminal-test-{}", std::process::id()))
}

/// The vault shells start in, with a big file to `cat`.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Vault");
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n");
    let line = "The quick brown fox jumps over the lazy dog, again and again and again.\n";
    let _ = std::fs::write(scratch_dir().join("big.txt"), line.repeat(40_000_000 / line.len()));
    vault
}

fn text(pane: &Entity<TerminalPane>, cx: &mut AsyncApp) -> Vec<String> {
    cx.update(|cx| pane.read(cx).terminal().map(|t| t.text()).unwrap_or_default())
}

fn has(pane: &Entity<TerminalPane>, needle: &str, cx: &mut AsyncApp) -> bool {
    text(pane, cx).iter().any(|line| line.contains(needle))
}

fn pane_bounds(pane: &Entity<TerminalPane>, cx: &mut AsyncApp) -> Bounds<Pixels> {
    cx.update(|cx| pane.read(cx).bounds)
}

/// Sends a gpui pointer event (as the Settings and tools checks do).
fn pointer(d: &Driver, input: PlatformInput, cx: &mut AsyncApp) {
    d.with_window(cx, |window, cx| {
        window.dispatch_event(input, cx);
    });
    d.draw();
}

/// The window position of a cell's centre.
fn cell_point(pane: &Entity<TerminalPane>, row: usize, column: usize, cx: &mut AsyncApp) -> Point<Pixels> {
    cx.update(|cx| {
        let pane = pane.read(cx);
        let cell = pane.cell.expect("drawn");
        point(pane.bounds.left() + px(super::PAD_LEFT) + cell.width * (column as f32 + 0.5), pane.bounds.top() + px(super::PAD_TOP) + cell.height * (row as f32 + 0.5))
    })
}

fn row_of(pane: &Entity<TerminalPane>, needle: &str, cx: &mut AsyncApp) -> Option<(usize, usize)> {
    cx.update(|cx| {
        let snapshot = pane.read(cx).terminal()?.snapshot(false);
        snapshot.rows.iter().enumerate().rev().find_map(|(row, r)| r.text.find(needle).map(|at| (row, r.text[..at].chars().count())))
    })
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    let Some(mut d) = Driver::new("terminal", workspace, window, path, cx) else {
        log::error!("terminal: no window");
        return;
    };
    *service::TEST_LOG.lock().unwrap() = Some(Vec::new());
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let canonical = std::fs::canonicalize(&vault).unwrap_or(vault.clone());
    // `/bin/sh` for the scripted part; one login shell below.
    // SAFETY: set before any terminal spawns; nothing reads it concurrently.
    unsafe { std::env::set_var("NOTOLIBRA_TERMINAL_SHELL", "/bin/sh") };
    d.frames(500, cx).await;

    // The applet from a new tab's launcher.
    d.act(cx, |ws, window, cx| ws.new_tab(None, window, cx));
    d.frames(200, cx).await;
    d.type_text("terminal");
    d.frames(100, cx).await;
    d.key(36, "\r", 0);
    let opened = d.until(3000, cx, |cx| {
        let (id, kind, _) = d.active(cx);
        kind == "terminal" && d.read(cx, |ws, _| ws.terminal(&id).is_some())
    })
    .await
    .is_some();
    let (id, _, _) = d.active(cx);
    let title = d.read(cx, |ws, _| ws.pane(&id).map(|p| p.title()).unwrap_or_default());
    d.ok("the launcher's Terminal applet opens a terminal in its tab", opened && title == "Terminal", &title);
    let Some(pane) = d.read(cx, |ws, _| ws.terminal(&id)) else {
        d.summary();
        return;
    };
    // Maximized, as the Electron pictures are taken.
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(300, cx).await;
    let focus = cx.update(|cx| pane.read(cx).focus_handle.clone());
    d.with_window(cx, |window, cx| window.focus(&focus, cx));
    let prompt = d.until(5000, cx, |cx| !text(&pane, cx).is_empty()).await;
    d.ok("the shell starts and prints its prompt", prompt.is_some(), "nothing");

    // Commands typed through real keys, and their output.
    d.type_text("echo hello-$((6*7))\n");
    let echoed = d.until(5000, cx, |cx| has(&pane, "hello-42", cx)).await.is_some();
    d.ok("a typed command runs and its output shows", echoed, format!("{:?}", text(&pane, cx)));
    d.type_text("pwd\n");
    let cwd = canonical.to_string_lossy().into_owned();
    let pwd = d.until(5000, cx, |cx| has(&pane, &cwd, cx)).await.is_some();
    d.ok("the shell starts in the vault folder", pwd, format!("{cwd} in {:?}", text(&pane, cx)));
    d.type_text("echo \"[$TERM|$COLORTERM|$NOTOLIBRA_CAPTURE]\"\n");
    let env = d.until(5000, cx, |cx| has(&pane, "[xterm-256color|truecolor|]", cx)).await.is_some();
    d.ok("TERM and COLORTERM are set and this app's variables removed", env, format!("{:?}", text(&pane, cx).last()));

    // Colours from the 16 and the theme.
    d.type_text("printf '\\033[31mred\\033[0m \\033[1;32mbold\\033[0m \\033[44mback\\033[0m https://example.com/docs?page=2.\\n'\n");
    d.until(5000, cx, |cx| has(&pane, "red bold back", cx)).await;
    d.frames(200, cx).await;
    let colours = cx.update(|cx| {
        let snapshot = pane.read(cx).terminal().unwrap().snapshot(true);
        let row = snapshot.rows.iter().rev().find(|r| r.text.starts_with("red bold back"))?;
        Some((row.runs.first()?.color, row.runs.iter().find(|r| r.text == "bold")?.color, row.fills.first()?.color))
    });
    d.ok("ANSI colours draw in xterm.js's palette (bold in the bright twin)", colours == Some((terminal_core::XTERM_ANSI[1], terminal_core::XTERM_ANSI[10], terminal_core::XTERM_ANSI[4])), format!("{colours:?}"));
    d.shot("colours", Some(pane_bounds(&pane, cx)), cx).await;

    // A web link: hovered, then clicked.
    if let Some((row, column)) = row_of(&pane, "https://example.com", cx) {
        let at = cell_point(&pane, row, column + 4, cx);
        pointer(&d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }), cx);
        d.frames(50, cx).await;
        pointer(&d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx);
        pointer(&d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1 }), cx);
        let log = service::TEST_LOG.lock().unwrap().clone().unwrap_or_default();
        d.ok("a web link in the output opens, without its trailing period", log.iter().any(|l| l == "url:https://example.com/docs?page=2"), format!("{log:?}"));
    } else {
        d.ok("a web link in the output opens", false, "no link row");
    }

    // Selection with the pointer, and ⌘C.
    if let Some((row, column)) = row_of(&pane, "hello-42", cx) {
        let (from, to) = (cell_point(&pane, row, column, cx), cell_point(&pane, row, column + 7, cx) + point(px(3.), px(0.)));
        pointer(&d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from - point(px(3.), px(0.)), modifiers: Default::default(), click_count: 1, first_mouse: false }), cx);
        pointer(&d, PlatformInput::MouseMove(MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), modifiers: Default::default() }), cx);
        pointer(&d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers: Default::default(), click_count: 1 }), cx);
        d.frames(100, cx).await;
        d.shot("selection", Some(pane_bounds(&pane, cx)), cx).await;
        d.key(8, "c", CMD);
        let log = service::TEST_LOG.lock().unwrap().clone().unwrap_or_default();
        d.ok("dragging selects and ⌘C copies the selection", log.iter().any(|l| l == "copy:hello-42"), format!("{log:?}"));
        // A double click selects a word.
        let word = cell_point(&pane, row, column + 1, cx);
        pointer(&d, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: word, modifiers: Default::default(), click_count: 2, first_mouse: false }), cx);
        pointer(&d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: word, modifiers: Default::default(), click_count: 2 }), cx);
        let selected = cx.update(|cx| pane.read(cx).terminal().and_then(|t| t.selection_text()));
        d.ok("a double click selects a word", selected.as_deref() == Some("hello-42"), format!("{selected:?}"));
    }
    // ⌘V pastes the last copy at the prompt.
    d.key(9, "v", CMD);
    d.type_text("\n");
    let pasted = d.until(5000, cx, |cx| text(&pane, cx).iter().filter(|l| l.contains("hello-42")).count() >= 3).await.is_some();
    d.ok("⌘V pastes into the shell", pasted, format!("{:?}", text(&pane, cx)));

    // Resizing the pane resizes the shell.
    let before = cx.update(|cx| pane.read(cx).terminal().map(|t| t.size()));
    let _ = d.with_window(cx, |window, _| window.resize(size(px(1000.), px(640.))));
    crate::capture::mac::set_content_size(d.ns(), 1000., 640.);
    d.frames(400, cx).await;
    let after = cx.update(|cx| pane.read(cx).terminal().map(|t| t.size()));
    d.type_text("stty size\n");
    let expected = after.map(|(c, r)| format!("{r} {c}")).unwrap_or_default();
    let resized = d.until(5000, cx, |cx| has(&pane, &expected, cx)).await.is_some();
    d.ok("resizing the pane resizes the shell (stty size)", resized && before != after, format!("{before:?} → {after:?}, want {expected:?}"));
    // The last row ends inside the pane at several sizes.
    let mut inside = true;
    for (w, h) in [(1400., 900.), (1100., 873.), (900., 600.)] {
        let _ = d.with_window(cx, |window, _| window.resize(size(px(w), px(h))));
        crate::capture::mac::set_content_size(d.ns(), w as f64, h as f64);
        d.frames(300, cx).await;
        let (bounds, rows, cell) = cx.update(|cx| {
            let p = pane.read(cx);
            (p.bounds, p.terminal().map(|t| t.size().1).unwrap_or(0), p.cell.map(|c| c.height).unwrap_or(px(0.)))
        });
        let bottom = bounds.top() + px(super::PAD_TOP) + cell * rows as f32;
        inside &= bottom <= bounds.bottom();
    }
    d.ok("the last row always ends inside the pane", inside, "a row overran");
    d.shot("terminal", Some(pane_bounds(&pane, cx)), cx).await;
    // Back to the Electron capture's window for the later pictures.
    let _ = d.with_window(cx, |window, _| window.resize(size(px(1400.), px(900.))));
    crate::capture::mac::set_content_size(d.ns(), 1400., 900.);
    d.frames(300, cx).await;

    // Scrollback and the wheel; typing returns to the bottom.
    d.type_text("seq 1 3000; echo seq-$((1+1))\n");
    d.until(5000, cx, |cx| has(&pane, "seq-2", cx)).await;
    let at = cell_point(&pane, 3, 3, cx);
    pointer(&d, PlatformInput::ScrollWheel(ScrollWheelEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(400.))), modifiers: Default::default(), touch_phase: TouchPhase::Moved }), cx);
    let offset = cx.update(|cx| pane.read(cx).terminal().map(|t| t.snapshot(false).display_offset).unwrap_or(0));
    d.type_text(" ");
    let bottom = cx.update(|cx| pane.read(cx).terminal().map(|t| t.snapshot(false).display_offset).unwrap_or(1));
    d.ok("the wheel scrolls the scrollback and typing returns to the bottom", offset > 10 && bottom == 0, format!("{offset} then {bottom}"));
    d.key(51, "\u{7f}", 0);
    // ⌘K clears.
    d.key(40, "k", CMD);
    d.frames(100, cx).await;
    let cleared = cx.update(|cx| pane.read(cx).terminal().map(|t| (t.text().len(), t.snapshot(false).history)));
    d.ok("⌘K clears the screen and scrollback", cleared.is_some_and(|(lines, history)| lines <= 1 && history == 0), format!("{cleared:?}"));

    // Echo latency: from the key to the echoed character on screen.
    let mut echo = Vec::new();
    for ch in "echolatency".chars() {
        let Some((code, _)) = key_code(ch) else { continue };
        let count = |cx: &mut AsyncApp| text(&pane, cx).last().map(|l| l.matches(ch).count()).unwrap_or(0);
        let before = count(cx);
        let start = Instant::now();
        crate::capture::mac::post_key_with(d.ns(), code, &ch.to_string(), 0);
        loop {
            d.draw();
            if count(cx) > before || start.elapsed() > Duration::from_secs(2) {
                break;
            }
            d.wait(1, cx).await;
        }
        echo.push(start.elapsed().as_secs_f64() * 1000.);
        d.wait(40, cx).await;
    }
    log::info!("terminal: keystroke echo (key to drawn echo) {}", stats(&echo));
    d.key(32, "u", CTRL);
    d.ok("keystrokes echo within a frame or two", echo.iter().copied().fold(0., f64::max) < 50., stats(&echo));

    // Throughput, with the frames drawn meanwhile.
    for (label, command, marker) in [("yes | head -n 1000000", "yes | head -n 1000000; echo done-$((1+1))\n", "done-2"), ("cat 40 MB", "cat ../big.txt; echo done-$((2+1))\n", "done-3")] {
        d.type_text(command);
        let start = Instant::now();
        let mut frames = Vec::new();
        let mut work = Vec::new();
        loop {
            let frame = Instant::now();
            d.draw();
            frames.push(frame.elapsed().as_secs_f64() * 1000.);
            work.push(cx.update(|cx| pane.read(cx).prepaint.as_secs_f64() * 1000.));
            if has(&pane, marker, cx) || start.elapsed() > Duration::from_secs(60) {
                break;
            }
            d.wait(8, cx).await;
        }
        let elapsed = start.elapsed();
        log::info!("terminal: {label} in {elapsed:?}; frames meanwhile {}; the terminal's part (reading the screen, laying out rows) {}", stats(&frames), stats(&work));
        // Whole frames include the hidden window's wait for a drawable
        // (README, Known issues); the terminal's own work is what it controls.
        d.ok(&format!("{label} finishes without stalling the UI"), elapsed < Duration::from_secs(30) && work.iter().copied().fold(0., f64::max) < 16., format!("{elapsed:?}, frames {}, work {}", stats(&frames), stats(&work)));
    }
    d.key(40, "k", CMD);

    // A second terminal beside it ("New terminal"), with its own shell.
    let second = d.act(cx, |ws, window, cx| ws.new_terminal(Some(&id), window, cx)).unwrap_or_default();
    d.frames(300, cx).await;
    let second_pane = d.read(cx, |ws, _| ws.terminal(&second));
    let label = d.read(cx, |ws, _| ws.pane(&second).map(|p| p.title()).unwrap_or_default());
    let pids = |cx: &mut AsyncApp| {
        let a = cx.update(|cx| pane.read(cx).terminal().and_then(|t| t.pid()));
        let b = second_pane.as_ref().and_then(|p| cx.update(|cx| p.read(cx).terminal().and_then(|t| t.pid())));
        (a, b)
    };
    let (a, b) = pids(cx);
    d.ok("New terminal opens Terminal 2 beside it with its own shell", label == "Terminal 2" && a.is_some() && b.is_some() && a != b, format!("{label} {a:?} {b:?}"));

    // The shell's exit; any key starts a new one.
    if let Some(second_pane) = &second_pane {
        let focus = cx.update(|cx| second_pane.read(cx).focus_handle.clone());
        d.with_window(cx, |window, cx| window.focus(&focus, cx));
        d.until(5000, cx, |cx| !text(second_pane, cx).is_empty()).await;
        d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
        d.frames(300, cx).await;
        d.type_text("exit 3\n");
        let exited = d.until(5000, cx, |cx| has(second_pane, "[The shell exited with code 3. Press any key to start a new one.]", cx)).await.is_some();
        d.ok("the shell's exit is shown", exited, format!("{:?}", text(second_pane, cx)));
        d.shot("exited", Some(pane_bounds(second_pane, cx)), cx).await;
        d.type_text("x");
        d.frames(300, cx).await;
        d.type_text("echo again\n");
        let again = d.until(5000, cx, |cx| has(second_pane, "again", cx)).await.is_some();
        d.ok("a key starts a new shell", again, format!("{:?}", text(second_pane, cx)));
    }

    // Closing a tab ends its shell, not the other one, nor anything else.
    let (a, b) = pids(cx);
    let mut bystander = std::process::Command::new("/bin/sleep").arg("30").spawn().expect("sleep");
    d.act(cx, |ws, window, cx| ws.close(&second, window, cx));
    d.frames(200, cx).await;
    let gone = d.until(4000, cx, |_| b.is_some_and(|pid| unsafe { libc::kill(pid, 0) } != 0)).await.is_some();
    let other = a.is_some_and(|pid| unsafe { libc::kill(pid, 0) } == 0);
    let alive = bystander.try_wait().map(|s| s.is_none()).unwrap_or(false);
    d.ok("closing a terminal ends only its own shell", gone && other && alive, format!("closed gone {gone}, other alive {other}, bystander alive {alive}"));
    let _ = bystander.kill();
    let _ = bystander.wait();

    // The login shell (`$SHELL -l`) starts in the vault too.
    // SAFETY: as above.
    unsafe { std::env::remove_var("NOTOLIBRA_TERMINAL_SHELL") };
    let login = d.act(cx, |ws, window, cx| ws.new_terminal(Some(&id), window, cx)).unwrap_or_default();
    d.frames(300, cx).await;
    if let Some(login_pane) = d.read(cx, |ws, _| ws.terminal(&login)) {
        let focus = cx.update(|cx| login_pane.read(cx).focus_handle.clone());
        d.with_window(cx, |window, cx| window.focus(&focus, cx));
        d.frames(1500, cx).await;
        d.type_text("pwd\n");
        let started = d.until(15_000, cx, |cx| has(&login_pane, &cwd, cx)).await.is_some();
        d.ok("the login shell starts in the vault folder", started, format!("{:?}", text(&login_pane, cx)));
        d.act(cx, |ws, window, cx| ws.close(&login, window, cx));
    }
    // Closing the first one too: no shell of this run is left.
    d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    d.frames(200, cx).await;
    let left = d.until(4000, cx, |_| a.is_some_and(|pid| unsafe { libc::kill(pid, 0) } != 0)).await.is_some();
    d.ok("closing the last terminal ends its shell", left, format!("{a:?}"));
    d.summary();
    *service::TEST_LOG.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(scratch_dir());
}
