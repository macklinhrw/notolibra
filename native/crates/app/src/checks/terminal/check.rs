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
//! ⌥⌘K, a web link, `open <url>` and `$BROWSER` in the shell, scrollback, a second terminal, the shell's exit and
//! restart, that closing a tab ends only its own shell, and a terminal
//! coming back after a restart (its history, colours and folder) and its
//! saved history going when its tab closes. It measures
//! keystroke echo latency and throughput (`yes | head -n 1000000` and
//! `cat` of a 40 MB file) with the frame times meanwhile. Pictures go
//! beside the capture path (`native-terminal-<state>.png`).
//!
//! `NOTOLIBRA_TERMINAL_TEST=quit`, then `=relaunch` (both with the same
//! `NOTOLIBRA_SUPPORT_DIR` and `NOTOLIBRA_VAULT`, and
//! `NOTOLIBRA_TERMINAL_SHELL=/bin/sh`), checks a real restart instead: the
//! first run leaves three terminals open and quits; the second finds them
//! back, the shown one restored at launch, a hidden one restored when
//! shown, in the folder its shell was in, and a hidden one, never built,
//! losing its saved history when its tab closes.

use crate::checks::code::check::{ALT, CMD, CTRL, Driver, SHIFT, key_code, stats};
use crate::code::service;
use crate::terminal::TerminalPane;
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
        point(
            pane.bounds.left() + px(crate::terminal::PAD_LEFT) + cell.width * (column as f32 + 0.5),
            pane.bounds.top() + px(crate::terminal::PAD_TOP) + cell.height * (row as f32 + 0.5),
        )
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
    match std::env::var("NOTOLIBRA_TERMINAL_TEST").as_deref() {
        Ok("quit") => return before_quit(&mut d, cx).await,
        Ok("relaunch") => return relaunched(&mut d, cx).await,
        _ => {}
    }
    *service::TEST_LOG.lock().unwrap() = Some(Vec::new());
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let canonical = std::fs::canonicalize(&vault).unwrap_or(vault.clone());
    // `/bin/sh` for the scripted part; one login shell below.
    // SAFETY: set before any terminal spawns; nothing reads it concurrently.
    unsafe { std::env::set_var("NOTOLIBRA_TERMINAL_SHELL", "/bin/sh") };
    d.frames(500, cx).await;

    // The applet from a new tab's launcher.
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text("terminal");
    d.frames(100, cx).await;
    d.key(36, "\r", 0);
    let opened = d
        .until(3000, cx, |cx| {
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
    d.type_text("printf '\\033[31mred\\033[0m \\033[1;32mbold\\033[0m \\033[44mback\\033[0m https://example.invalid/docs?page=2.\\n'\n");
    d.until(5000, cx, |cx| has(&pane, "red bold back", cx)).await;
    d.frames(200, cx).await;
    let colours = cx.update(|cx| {
        let snapshot = pane.read(cx).terminal().unwrap().snapshot(true);
        let row = snapshot.rows.iter().rev().find(|r| r.text.starts_with("red bold back"))?;
        Some((row.runs.first()?.color, row.runs.iter().find(|r| r.text == "bold")?.color, row.fills.first()?.color))
    });
    d.ok(
        "ANSI colours draw in xterm.js's palette (bold in the bright twin)",
        colours == Some((terminal_core::XTERM_ANSI[1], terminal_core::XTERM_ANSI[10], terminal_core::XTERM_ANSI[4])),
        format!("{colours:?}"),
    );
    d.shot("colours", Some(pane_bounds(&pane, cx)), cx).await;

    // A web link: hovered, then clicked; it opens in the app's browser, as a
    // note's do (October 21, 2026; it went to the system's browser).
    if let Some((row, column)) = row_of(&pane, "https://example.invalid", cx) {
        let at = cell_point(&pane, row, column + 4, cx);
        pointer(&d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Default::default() }), cx);
        d.frames(50, cx).await;
        pointer(
            &d,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        pointer(
            &d,
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Default::default(), click_count: 1 }),
            cx,
        );
        d.frames(200, cx).await;
        let page = d.read(cx, |ws, _| ws.pane_showing_for_test("https://example.invalid/docs?page=2"));
        let log = service::TEST_LOG.lock().unwrap().clone().unwrap_or_default();
        let external = log.iter().any(|l| l.starts_with("url:"));
        d.ok(
            "a web link in the output opens in the app's browser, without its trailing period",
            page.is_some() && !external,
            format!("page {page:?}, log {log:?}"),
        );
        // Back to the terminal alone, maximized and focused, for what follows.
        if let Some(page) = page {
            d.act(cx, |ws, window, cx| ws.close(&page, window, cx));
        }
        d.act(cx, |ws, window, cx| {
            ws.activate(&id, true, window, cx);
            ws.maximize_active(true, window, cx);
        });
        d.frames(300, cx).await;
        d.with_window(cx, |window, cx| window.focus(&focus, cx));
    } else {
        d.ok("a web link in the output opens", false, "no link row");
    }

    // Programs open web pages in the app's browser too (`crate::terminal::browser`):
    // `open <url>`, and `$BROWSER`; `open` with anything else is macOS's.
    // Python's `webbrowser` reads `BROWSER`, and Jupyter hands it a local
    // redirect page.
    let redirect = vault.join("jpserver-open.html");
    let _ = std::fs::write(&redirect, "<p>jupyter</p>");
    let local = url::Url::from_file_path(&redirect).map(String::from).unwrap_or_default();
    let python = "python3 -c 'import sys, webbrowser; sys.exit(not webbrowser.open(sys.argv[1]))'";
    for (command, url) in
        [("open", "https://example.invalid/from-open"), ("\"$BROWSER\"", "https://example.invalid/from-browser"), (python, local.as_str())]
    {
        d.type_text(&format!("{command} {url} && echo opened-$?\n"));
        d.until(5000, cx, |cx| d.read(cx, |ws, _| ws.pane_showing_for_test(url).is_some())).await;
        let page = d.read(cx, |ws, _| ws.pane_showing_for_test(url));
        let log = service::TEST_LOG.lock().unwrap().clone().unwrap_or_default();
        d.ok(
            &format!("`{command} <url>` in the shell opens the page in the app's browser"),
            page.is_some() && !log.iter().any(|l| l.starts_with("url:")),
            format!("page {page:?}, log {log:?}, {:?}", text(&pane, cx).last()),
        );
        if let Some(page) = page {
            d.act(cx, |ws, window, cx| ws.close(&page, window, cx));
        }
        d.act(cx, |ws, window, cx| {
            ws.activate(&id, true, window, cx);
            ws.maximize_active(true, window, cx);
        });
        d.frames(200, cx).await;
        d.with_window(cx, |window, cx| window.focus(&focus, cx));
    }

    // Selection with the pointer, and ⌘C.
    if let Some((row, column)) = row_of(&pane, "hello-42", cx) {
        let (from, to) = (cell_point(&pane, row, column, cx), cell_point(&pane, row, column + 7, cx) + point(px(3.), px(0.)));
        pointer(
            &d,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from - point(px(3.), px(0.)),
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        pointer(
            &d,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }),
            cx,
        );
        pointer(
            &d,
            PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers: Default::default(), click_count: 1 }),
            cx,
        );
        d.frames(100, cx).await;
        d.shot("selection", Some(pane_bounds(&pane, cx)), cx).await;
        d.key(8, "c", CMD);
        let log = service::TEST_LOG.lock().unwrap().clone().unwrap_or_default();
        d.ok("dragging selects and ⌘C copies the selection", log.iter().any(|l| l == "copy:hello-42"), format!("{log:?}"));
        // A double click selects a word.
        let word = cell_point(&pane, row, column + 1, cx);
        pointer(
            &d,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: word,
                modifiers: Default::default(),
                click_count: 2,
                first_mouse: false,
            }),
            cx,
        );
        pointer(
            &d,
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: word,
                modifiers: Default::default(),
                click_count: 2,
            }),
            cx,
        );
        let selected = cx.update(|cx| pane.read(cx).terminal().and_then(|t| t.selection_text()));
        d.ok("a double click selects a word", selected.as_deref() == Some("hello-42"), format!("{selected:?}"));
    }
    // ⌘V pastes the last copy at the prompt.
    d.key(9, "v", CMD);
    d.type_text("\n");
    let pasted = d.until(5000, cx, |cx| text(&pane, cx).iter().filter(|l| l.contains("hello-42")).count() >= 3).await.is_some();
    d.ok("⌘V pastes into the shell", pasted, format!("{:?}", text(&pane, cx)));

    // Tab goes to the shell (its completion), not to the app's focus order
    // (Macklin, October 21, 2026: "trying to press tab to autocomplete in
    // the terminal applet isn't working, it tabs the active focused object
    // in the app"). `cat -t` shows a tab as ^I.
    d.type_text("cat -t\n");
    d.frames(200, cx).await;
    d.key(48, "\t", 0);
    d.type_text("tab-sent\n");
    d.key(2, "d", CTRL);
    let tabbed = d.until(5000, cx, |cx| has(&pane, "^Itab-sent", cx)).await.is_some();
    let focused = d.with_window(cx, |window, _| focus.is_focused(window)).unwrap_or(false);
    d.ok(
        "Tab reaches the shell and the terminal keeps the focus",
        tabbed && focused,
        format!("focused {focused}, {:?}", text(&pane, cx).last()),
    );
    d.key(48, "\t", SHIFT);
    d.frames(100, cx).await;
    let focused = d.with_window(cx, |window, _| focus.is_focused(window)).unwrap_or(false);
    d.ok("Shift-Tab stays in the terminal too", focused, "focus moved");
    d.key(32, "u", CTRL);

    // Resizing the pane resizes the shell.
    let before = cx.update(|cx| pane.read(cx).terminal().map(|t| t.size()));
    let _ = d.with_window(cx, |window, _| window.resize(size(px(1000.), px(640.))));
    crate::capture::mac::set_content_size(d.ns(), 1000., 640.);
    d.frames(400, cx).await;
    let after = cx.update(|cx| pane.read(cx).terminal().map(|t| t.size()));
    d.type_text("stty size\n");
    let expected = after.map(|(c, r)| format!("{r} {c}")).unwrap_or_default();
    let resized = d.until(5000, cx, |cx| has(&pane, &expected, cx)).await.is_some();
    d.ok(
        "resizing the pane resizes the shell (stty size)",
        resized && before != after,
        format!("{before:?} → {after:?}, want {expected:?}"),
    );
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
        let bottom = bounds.top() + px(crate::terminal::PAD_TOP) + cell * rows as f32;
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
    pointer(
        &d,
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(400.))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
        }),
        cx,
    );
    let offset = cx.update(|cx| pane.read(cx).terminal().map(|t| t.snapshot(false).display_offset).unwrap_or(0));
    d.type_text(" ");
    let bottom = cx.update(|cx| pane.read(cx).terminal().map(|t| t.snapshot(false).display_offset).unwrap_or(1));
    d.ok(
        "the wheel scrolls the scrollback and typing returns to the bottom",
        offset > 10 && bottom == 0,
        format!("{offset} then {bottom}"),
    );
    d.key(51, "\u{7f}", 0);
    // ⌥⌘K clears (⌘K is the palette's since November 3, 2026; docs/keymaps.md).
    d.key(40, "k", CMD | ALT);
    d.frames(100, cx).await;
    let cleared = cx.update(|cx| pane.read(cx).terminal().map(|t| (t.text().len(), t.snapshot(false).history)));
    d.ok(
        "⌥⌘K clears the screen and scrollback",
        cleared.is_some_and(|(lines, history)| lines <= 1 && history == 0),
        format!("{cleared:?}"),
    );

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
    for (label, command, marker) in [
        ("yes | head -n 1000000", "yes | head -n 1000000; echo done-$((1+1))\n", "done-2"),
        ("cat 40 MB", "cat ../big.txt; echo done-$((2+1))\n", "done-3"),
    ] {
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
        log::info!(
            "terminal: {label} in {elapsed:?}; frames meanwhile {}; the terminal's part (reading the screen, laying out rows) {}",
            stats(&frames),
            stats(&work)
        );
        // Whole frames include the hidden window's wait for a drawable
        // (README, Known issues); the terminal's own work is what it controls.
        d.ok(
            &format!("{label} finishes without stalling the UI"),
            elapsed < Duration::from_secs(30) && work.iter().copied().fold(0., f64::max) < 16.,
            format!("{elapsed:?}, frames {}, work {}", stats(&frames), stats(&work)),
        );
    }
    d.key(40, "k", CMD | ALT);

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
    d.ok(
        "New terminal opens Terminal 2 beside it with its own shell",
        label == "Terminal 2" && a.is_some() && b.is_some() && a != b,
        format!("{label} {a:?} {b:?}"),
    );

    // The shell's exit; any key starts a new one.
    if let Some(second_pane) = &second_pane {
        let focus = cx.update(|cx| second_pane.read(cx).focus_handle.clone());
        d.with_window(cx, |window, cx| window.focus(&focus, cx));
        d.until(5000, cx, |cx| !text(second_pane, cx).is_empty()).await;
        d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
        d.frames(300, cx).await;
        d.type_text("exit 3\n");
        let exited = d
            .until(5000, cx, |cx| has(second_pane, "[The shell exited with code 3. Press any key to start a new one.]", cx))
            .await
            .is_some();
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
    d.ok(
        "closing a terminal ends only its own shell",
        gone && other && alive,
        format!("closed gone {gone}, other alive {other}, bystander alive {alive}"),
    );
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
        // After the user's startup files, the app's `open` is still first.
        d.type_text("command -v open\n");
        let first = d.until(5000, cx, |cx| has(&login_pane, "terminal/bin/open", cx)).await.is_some();
        d.ok("the login shell finds the app's `open` first on PATH", first, format!("{:?}", text(&login_pane, cx)));
        d.act(cx, |ws, window, cx| ws.close(&login, window, cx));
    }
    // After a restart: the terminal's history, with its colours, above a
    // new shell in the folder it was in (`crate::terminal::saved`).
    let terminal_id =
        d.read(cx, |ws, _| ws.pane(&id).and_then(|p| p.state.get("terminalId")?.as_str().map(str::to_owned))).unwrap_or_default();
    let _ = std::fs::create_dir_all(vault.join("Projects"));
    let focus = cx.update(|cx| pane.read(cx).focus_handle.clone());
    d.with_window(cx, |window, cx| window.focus(&focus, cx));
    d.type_text("cd Projects; printf '\\033[31mbefore-\\162estart\\033[0m\\n'\n");
    d.until(5000, cx, |cx| has(&pane, "before-restart", cx)).await;
    if let Some(save) = cx.update(|cx| pane.read(cx).saver(true)) {
        save();
    }
    let saved = crate::terminal::saved::load(&terminal_id);
    let projects = canonical.join("Projects");
    d.ok(
        "a terminal saves its screen and its shell's folder",
        saved.as_ref().is_some_and(|s| s.screen.contains("before-restart") && s.cwd.as_deref() == Some(projects.as_path())),
        format!("{:?}", saved.as_ref().map(|s| (&s.cwd, s.columns, s.lines, s.screen.len()))),
    );
    // `/bin/sh` again: the login shell can take longer than the wait.
    // SAFETY: as above.
    unsafe { std::env::set_var("NOTOLIBRA_TERMINAL_SHELL", "/bin/sh") };
    let restored = cx.new(|cx| TerminalPane::new(vault.clone(), Some(terminal_id.clone()), cx));
    // The old prompt is in the history; the new one comes after the note.
    let prompted =
        |lines: &[String]| lines.iter().skip_while(|l| *l != "[Restored from the last session]").skip(1).any(|l| !l.trim().is_empty());
    let shown = d.until(5000, cx, |cx| prompted(&text(&restored, cx))).await.is_some();
    let lines = text(&restored, cx);
    let marker = lines.iter().position(|l| l == "before-restart");
    let note = lines.iter().position(|l| l == "[Restored from the last session]");
    d.ok(
        "a restored terminal shows its history above the note and a new prompt",
        shown && marker.is_some() && note.is_some() && marker < note,
        format!("prompt {shown}, marker {marker:?}, note {note:?}, last lines {:?}", lines.iter().rev().take(5).collect::<Vec<_>>()),
    );
    let red = cx.update(|cx| {
        let snapshot = restored.read(cx).terminal()?.snapshot(false);
        snapshot.rows.iter().find(|r| r.text.starts_with("before-restart")).and_then(|r| r.runs.first()).map(|run| run.color)
    });
    d.ok("its colours come back", red == Some(terminal_core::XTERM_ANSI[1]), format!("{red:?}"));
    if let Some(terminal) = cx.update(|cx| restored.read(cx).terminal().cloned()) {
        terminal.write(b"pwd\r".to_vec());
    }
    let folder = projects.to_string_lossy().into_owned();
    let pwd = d.until(5000, cx, |cx| text(&restored, cx).iter().skip(note.unwrap_or(0)).any(|l| l == &folder)).await.is_some();
    d.ok("its new shell starts in the folder the old one was in", pwd, format!("{:?}", text(&restored, cx).last()));
    // Only its shell ends here: the saved history stays for the tab.
    cx.update(|cx| restored.read(cx).terminal().map(|t| t.shutdown()));
    drop(restored);

    // Closing the first one too: no shell of this run is left, and its
    // saved history goes with its tab.
    d.act(cx, |ws, window, cx| ws.close(&id, window, cx));
    d.frames(200, cx).await;
    let left = d.until(4000, cx, |_| a.is_some_and(|pid| unsafe { libc::kill(pid, 0) } != 0)).await.is_some();
    d.ok("closing the last terminal ends its shell", left, format!("{a:?}"));
    d.ok("closing a terminal's tab deletes its saved history", crate::terminal::saved::load(&terminal_id).is_none(), &terminal_id);
    d.summary();
    *service::TEST_LOG.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(scratch_dir());
}

/// What each of the restart check's terminals prints (octal escapes, so
/// the echoed command doesn't contain it), and the text it shows.
const RESTART: [(&str, &str); 3] = [
    ("cd Projects; printf '\\033[31mterminal-\\157ne\\033[0m\\n'\r", "terminal-one"),
    ("printf 'terminal-\\164wo\\n'\r", "terminal-two"),
    ("printf 'terminal-\\164hree\\n'\r", "terminal-three"),
];

/// The restart check's first run: Terminal (in `Projects`), Terminal 2
/// and Terminal 3 as tabs of one group, the last shown; then the app quits.
async fn before_quit(d: &mut Driver, cx: &mut AsyncApp) {
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let _ = std::fs::create_dir_all(vault.join("Projects"));
    d.frames(300, cx).await;
    let mut from: Option<String> = None;
    for (command, marker) in RESTART {
        let id = match &from {
            None => d.act(cx, |ws, window, cx| ws.open_terminal(None, window, cx)).flatten(),
            Some(first) => d.act(cx, |ws, window, cx| ws.new_terminal(Some(first), window, cx)),
        };
        let Some(id) = id else { break };
        from.get_or_insert(id.clone());
        d.frames(200, cx).await;
        let Some(pane) = d.read(cx, |ws, _| ws.terminal(&id)) else { break };
        d.until(5000, cx, |cx| !text(&pane, cx).is_empty()).await;
        if let Some(terminal) = cx.update(|cx| pane.read(cx).terminal().cloned()) {
            terminal.write(command.as_bytes().to_vec());
        }
        let shown = d.until(5000, cx, |cx| has(&pane, marker, cx)).await.is_some();
        d.ok(&format!("{marker} runs before the quit"), shown, format!("{:?}", text(&pane, cx)));
    }
    let (id, kind, _) = d.active(cx);
    let label = d.read(cx, |ws, _| ws.pane(&id).map(|p| p.title()).unwrap_or_default());
    d.ok("Terminal 3 is the tab shown at the quit", kind == "terminal" && label == "Terminal 3", &label);
    d.summary();
}

/// The restart check's second run.
async fn relaunched(d: &mut Driver, cx: &mut AsyncApp) {
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    let projects = std::fs::canonicalize(vault.join("Projects")).unwrap_or_default().to_string_lossy().into_owned();
    d.frames(300, cx).await;
    let tabs: Vec<(String, String, String)> = d.read(cx, |ws, _| {
        ws.ordered_panes()
            .into_iter()
            .filter_map(|id| {
                let pane = ws.pane(&id).filter(|p| p.kind == "terminal")?;
                Some((id.clone(), pane.title(), pane.state.get("terminalId")?.as_str()?.to_owned()))
            })
            .collect()
    });
    let find = |label: &str| tabs.iter().find(|(_, l, _)| l == label).cloned();
    let (Some(one), Some(two), Some(three)) = (find("Terminal"), find("Terminal 2"), find("Terminal 3")) else {
        d.ok("the three terminals are back as tabs", false, format!("{tabs:?}"));
        d.summary();
        return;
    };
    d.ok("the three terminals are back as tabs", tabs.len() == 3, format!("{tabs:?}"));
    let restored = |pane: &Entity<TerminalPane>, marker: &str, cx: &mut AsyncApp| {
        let lines = text(pane, cx);
        let at = lines.iter().position(|l| l == marker);
        let note = lines.iter().position(|l| l == "[Restored from the last session]");
        at.is_some() && note.is_some() && at < note && lines.len() > note.unwrap_or(0) + 1
    };

    // The tab shown at the quit is built at launch.
    let shown = d.read(cx, |ws, _| ws.terminal(&three.0));
    let back = match &shown {
        Some(pane) => d.until(5000, cx, |cx| restored(pane, "terminal-three", cx)).await.is_some(),
        None => false,
    };
    d.ok(
        "the terminal shown at the quit comes back with its history and a new prompt",
        back,
        format!("{:?}", shown.as_ref().map(|p| text(p, cx))),
    );
    if let Some(pane) = &shown {
        d.shot("restored", Some(pane_bounds(pane, cx)), cx).await;
    }

    // A hidden one, never built: closing its tab forgets its history.
    let unbuilt = d.read(cx, |ws, _| ws.terminal(&two.0).is_none());
    let kept = crate::terminal::saved::load(&two.2).is_some_and(|s| s.screen.contains("terminal-two"));
    d.act(cx, |ws, window, cx| ws.close(&two.0, window, cx));
    d.frames(100, cx).await;
    let forgotten = crate::terminal::saved::load(&two.2).is_none();
    d.ok(
        "a hidden terminal's history waits until it's shown, and goes when its tab closes",
        unbuilt && kept && forgotten,
        format!("unbuilt {unbuilt}, kept {kept}, forgotten {forgotten}"),
    );

    // The other hidden one, shown: its history, colours and folder.
    d.act(cx, |ws, window, cx| ws.activate(&one.0, true, window, cx));
    d.until(5000, cx, |cx| d.read(cx, |ws, _| ws.terminal(&one.0).is_some())).await;
    let pane = d.read(cx, |ws, _| ws.terminal(&one.0));
    let Some(pane) = pane else {
        d.ok("a hidden terminal comes back when shown", false, "not built");
        d.summary();
        return;
    };
    let back = d.until(5000, cx, |cx| restored(&pane, "terminal-one", cx)).await.is_some();
    let red = cx.update(|cx| {
        let snapshot = pane.read(cx).terminal()?.snapshot(false);
        snapshot.rows.iter().find(|r| r.text.starts_with("terminal-one")).and_then(|r| r.runs.first()).map(|run| run.color)
    });
    d.ok(
        "a hidden terminal comes back when shown, colours too",
        back && red == Some(terminal_core::XTERM_ANSI[1]),
        format!("{red:?} {:?}", text(&pane, cx)),
    );
    if let Some(terminal) = cx.update(|cx| pane.read(cx).terminal().cloned()) {
        terminal.write(b"pwd\r".to_vec());
    }
    let folder = d
        .until(5000, cx, |cx| text(&pane, cx).iter().skip_while(|l| *l != "[Restored from the last session]").any(|l| l == &projects))
        .await
        .is_some();
    d.ok("its new shell starts in the folder the old one was in", folder, format!("{projects} in {:?}", text(&pane, cx).last()));
    d.summary();
}
