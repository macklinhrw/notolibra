//! Verification runs that don't disturb the person at the computer: the
//! window goes off-screen behind other windows, and a picture of it is saved
//! from the window server instead of the screen.

use crate::browser_pane::BrowserPane;
use gpui_kit::*;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[cfg(target_os = "macos")]
pub mod screen_guard;

/// Moves the window off-screen and behind other windows, and starts the
/// guard that logs anything of the run's showing on screen
/// ([`screen_guard`]) and the corner guard, which logs `corners: FAIL` for a
/// fill past a rounded element's curve or a shadow cut by its element's own
/// box (gpui-fast's `corner_guard`; docs/design-system.md, Corners and shadows).
pub fn move_offscreen(window: &mut Window) {
    set_corner_guard(true);
    // Surfaces drawn over the window without the floating material (`ui::floating`):
    // `floating: FAIL` (gpui-fast's `floating_guard`).
    gpui_kit::set_floating_guard(true);
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = mac::ns_window(window) {
        mac::move_offscreen(ns_window);
        screen_guard::start();
    }
}

/// Waits for the first page load, shows a page alert (a GPUI dialog drawn
/// over the page), then saves a picture of the window to `path`.
pub async fn after_page_load(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: PathBuf, cx: &mut AsyncApp) {
    if std::env::var_os("NOTOLIBRA_DARK_TEST").is_some() {
        // From the first frame: see dark_mode_check.
        crate::dark_mode_check::run(browser, window, &path, cx).await;
        return;
    }
    // While the display sleeps gpui's display link stops and nothing lays
    // the page out; ask for frames as AppKit would.
    #[cfg(target_os = "macos")]
    let ns = mac::ns_window_of(window, cx).map(|p| p as usize);
    let timer = |ms| cx.background_executor().timer(Duration::from_millis(ms));
    for _ in 0..300 {
        timer(100).await;
        #[cfg(target_os = "macos")]
        if let Some(ns) = ns {
            mac::draw_frame(ns as *mut _);
        }
        let loaded = cx.update(|cx| browser.read(cx).has_loaded_page());
        if loaded {
            break;
        }
    }
    timer(1500).await;
    if let Some(list) = std::env::var_os("NOTOLIBRA_SAVE_PAGES") {
        let out = path.parent().map(Path::to_path_buf).unwrap_or_default();
        #[cfg(target_os = "macos")]
        let frame = move || {
            if let Some(ns) = ns {
                mac::draw_frame(ns as *mut _);
            }
        };
        #[cfg(not(target_os = "macos"))]
        let frame = || {};
        crate::save_page_runs::run(browser, Path::new(&list), &out, frame, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_INPUT_TEST").is_some() {
        input_test(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_ENGINE_UI_TEST").is_some() {
        crate::engine_ui_check::run(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_SITE_STYLES_TEST").is_some() {
        crate::site_styles_check::run(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_PLAYER_TEST").is_some() {
        crate::player_check::run(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_FLASH_TEST").is_some() {
        crate::flash_check::run(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_WEBPDF_TEST").is_some() {
        crate::web_pdf_check::run(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_EDGES_TEST").is_some() {
        crate::edges_check::run(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_NAV_TEST").is_some() {
        navigation_test(browser, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_YOUTUBE_TEST").is_some() {
        youtube_test(browser, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_ADBLOCK_TEST").is_some() {
        ad_block_test(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_WHEEL_TEST").is_some() {
        wheel_test(browser, window, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_PINCH_TEST").is_some() {
        pinch_test(browser, window, cx).await;
        return;
    }
    #[cfg(target_os = "macos")]
    if std::env::var_os("NOTOLIBRA_HOVER_TEST").is_some() {
        crate::hover_check::run(browser, window, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_SCROLL_TEST").is_some() {
        scroll_test(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_DRAG_TEST").is_some() {
        drag_divider(browser, window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_RESIZE_ANIMATE").is_some() {
        animated_resize(window, &path, cx).await;
        return;
    }
    if std::env::var_os("NOTOLIBRA_RESIZE_TEST").is_some() {
        resize_sequence(window, &path, cx).await;
        return;
    }
    let _ = cx.update(|cx| browser.read(cx).run_script("setTimeout(() => alert('A page dialog, drawn by GPUI over the page'), 10)"));
    timer(1500).await;
    let _ = window.update(cx, |_, window, _| {
        #[cfg(target_os = "macos")]
        match mac::ns_window(window).map(|ns_window| mac::save_window_png(ns_window, &path)) {
            Some(Ok(())) => log::info!("saved window picture to {}", path.display()),
            Some(Err(error)) => log::error!("cannot save window picture: {error:#}"),
            None => log::error!("no native window"),
        }
    });
}

/// The page `input_test` loads: a text field whose contents become the title.
pub const INPUT_TEST_PAGE: &str = "data:text/html,<title>ready</title><input id=i style='position:absolute;left:20px;top:20px;width:300px;height:40px;font-size:20px'><script>i.addEventListener('input',()=>document.title='typed:'+i.value)</script>";

/// Clicks the test page's text field and types "hello" with events posted to
/// the application's queue (so AppKit delivers them as real input), then
/// checks the page received them through the title.
async fn input_test(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    // Click once the page shows (it takes input only then): in hidden runs
    // its first frame can come a few seconds after the load.
    for _ in 0..100 {
        if cx.update(|cx| browser.read(cx).reveal_state_for_test().1) {
            break;
        }
        #[cfg(target_os = "macos")]
        if let Some(ns) = mac::ns_window_of(window, cx) {
            mac::draw_frame(ns);
        }
        timer(50).await;
    }
    let Some((x, y)) = cx.update(|cx| browser.read(cx).page_origin()) else {
        log::error!("the page has no layout yet");
        return;
    };
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = ns_window {
        let ns_window = ns_window as *mut _;
        let (field_x, field_y) = (x as f64 + 60., y as f64 + 40.);
        mac::post_mouse(ns_window, mac::MouseKind::Down, field_x, field_y);
        mac::post_mouse(ns_window, mac::MouseKind::Up, field_x, field_y);
        timer(300).await;
        for (key_code, character) in [(4u16, "h"), (14, "e"), (37, "l"), (37, "l"), (31, "o")] {
            mac::post_key(ns_window, true, key_code, character);
            mac::post_key(ns_window, false, key_code, character);
            timer(40).await;
        }
    }
    timer(800).await;
    let title = cx.update(|cx| browser.read(cx).title.clone());
    log::info!("page title after typing: {title}");
    let _ = window.update(cx, |_, window, _| {
        #[cfg(target_os = "macos")]
        if let Some(ns_window) = mac::ns_window(window) {
            let _ = mac::save_window_png(ns_window, path);
        }
    });
}

/// Scrolls the page by script and checks the GPUI scrollbar follows, then drags
/// the scrollbar thumb with synthetic mouse events and checks the page scrolls.
/// Embed interaction with real events (`editor::embed_ui`), on the first
/// embed that can be resized (or played): `resize` opens resize mode from
/// the context menu, steps it with arrow keys, drags the corner and resets
/// the size; `hover` points at the embed and clicks Edit embed; `play`
/// starts a player (muted) and reads its time and frame. Logs `embeds:`
/// lines and saves pictures beside `path`.
#[cfg(target_os = "macos")]
async fn embed_test(
    kind: &str,
    editor: Entity<crate::editor::NoteEditor>,
    window: AnyWindowHandle,
    ns_window: usize,
    path: &std::path::Path,
    cx: &mut AsyncApp,
) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let ns_window = ns_window as *mut objc2::runtime::AnyObject;
    let frame = || mac::draw_frame(ns_window);
    // The window server's picture trails the last drawn frame: draw again
    // after a pause first.
    let save = |name: &str| {
        let _ = mac::save_window_png(ns_window, &path.with_file_name(name));
    };
    let settle = || async {
        for _ in 0..2 {
            timer(120).await;
            mac::draw_frame(ns_window);
        }
    };
    // A frame that repaints (an unchanged view presents nothing new).
    let repaint = |cx: &mut AsyncApp| {
        cx.update(|cx| editor.update(cx, |_, cx| cx.notify()));
        mac::draw_frame(ns_window);
    };
    let _ = window.update(cx, |_, window, cx| {
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    });
    frame();
    let embeds = cx.update(|cx| editor.read(cx).embeds_for_test());
    let lines = |cx: &mut AsyncApp| {
        let text = cx.update(|cx| editor.read(cx).text().to_owned());
        text.lines().filter(|l| l.contains("![")).map(str::to_owned).collect::<Vec<_>>()
    };
    let gpui_event = |position: Point<Pixels>, kind: u8| match kind {
        0 => PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }),
        1 => PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position, modifiers: Default::default(), click_count: 1 }),
        _ => PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() }),
    };
    let key = |code: u16, chars: &str| {
        mac::post_key(ns_window, true, code, chars);
        mac::post_key(ns_window, false, code, chars);
        mac::draw_frame(ns_window);
    };
    match kind {
        "resize" => {
            let Some((source, _, Some(target))) = embeds.iter().find(|e| e.2.is_some()).cloned() else {
                log::info!("embeds: nothing to resize");
                return;
            };
            log::info!("embeds: resizing {source:?}, box {target:?}");
            let menu = |cx: &mut AsyncApp| {
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(gpui_event(target.center(), 0), cx);
                    window.dispatch_event(gpui_event(target.center(), 1), cx);
                });
            };
            menu(cx);
            timer(150).await;
            frame();
            timer(100).await;
            frame();
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-menu.png");
            // The menu's first item, Resize, by keyboard.
            key(125, "\u{F701}");
            key(36, "\r");
            timer(100).await;
            frame();
            let width = cx.update(|cx| editor.read(cx).resize_for_test());
            log::info!("embeds: resize mode from the menu: {width:?}");
            timer(100).await;
            frame();
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-resize.png");
            for _ in 0..3 {
                key(124, "\u{F703}");
            }
            frame();
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-resize-keys.png");
            timer(700).await;
            frame();
            log::info!(
                "embeds: after three ArrowRight and the pause: {:?} {:?}",
                cx.update(|cx| editor.read(cx).resize_for_test()),
                lines(cx)
            );
            // Drag the corner 40px right and 20px down.
            let target = cx
                .update(|cx| editor.read(cx).embeds_for_test())
                .into_iter()
                .find(|e| e.0.start == source.start)
                .and_then(|e| e.2)
                .unwrap_or(target);
            let (x, y) = (f64::from(f32::from(target.right())) + 1., f64::from(f32::from(target.bottom())) + 1.);
            mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
            for step in 1..=4 {
                mac::send_mouse(ns_window, mac::MouseKind::Dragged, x + 10. * step as f64, y + 5. * step as f64);
                frame();
            }
            frame();
            log::info!("embeds: dragging, width {:?}", cx.update(|cx| editor.read(cx).resize_for_test()));
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-resize-drag.png");
            mac::send_mouse(ns_window, mac::MouseKind::Up, x + 40., y + 20.);
            frame();
            log::info!("embeds: after dragging the corner: {:?} {:?}", cx.update(|cx| editor.read(cx).resize_for_test()), lines(cx));
            key(36, "\r");
            log::info!("embeds: Enter ends resize mode: {:?}", cx.update(|cx| editor.read(cx).resize_for_test()));
            // Reset size: the menu's second item.
            menu(cx);
            timer(150).await;
            frame();
            key(125, "\u{F701}");
            key(125, "\u{F701}");
            key(36, "\r");
            timer(100).await;
            frame();
            log::info!("embeds: after Reset size: {:?}", lines(cx));
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-reset.png");
        }
        "hover" => {
            for (index, (source, bounds, _)) in embeds.iter().enumerate() {
                let at = point(bounds.center().x, bounds.top() + px(20.));
                // Twice: the editor's hitbox tests the pointer of the frame before.
                for _ in 0..2 {
                    let _ = window.update(cx, |_, window, cx| window.dispatch_event(gpui_event(at, 2), cx));
                    frame();
                }
                frame();
                settle().await;
                repaint(cx);
                settle().await;
                repaint(cx);
                settle().await;
                save(&format!("embeds-hover-{index}.png"));
                log::info!("embeds: hovering {source:?} at {at:?}: {:?}", cx.update(|cx| editor.read(cx).hovered_for_test()));
            }
            // Click Edit embed on the first: 4px in from the host's top right.
            if let Some((source, bounds, _)) = embeds.first() {
                let at = point(bounds.right() - px(30.), bounds.top() + px(8. + 4. + 10.));
                let _ = window.update(cx, |_, window, cx| window.dispatch_event(gpui_event(at, 2), cx));
                frame();
                let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
                mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
                mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
                frame();
                let selection = cx.update(|cx| editor.read(cx).selection());
                log::info!("embeds: Edit embed on {source:?} put the caret at {:?}", selection.head);
                settle().await;
                repaint(cx);
                settle().await;
                repaint(cx);
                settle().await;
                save("embeds-edit.png");
            }
        }
        "play" => {
            let Some((source, at)) = cx.update(|cx| editor.read(cx).play_button_for_test()) else {
                log::info!("embeds: nothing to play");
                return;
            };
            let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
            mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
            mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
            for _ in 0..16 {
                timer(50).await;
                frame();
            }
            log::info!("embeds: playing {source:?}: (time, playing, frame) {:?}", cx.update(|cx| editor.read(cx).player_for_test()));
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-play.png");
            mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
            mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
            frame();
            log::info!("embeds: paused: {:?}", cx.update(|cx| editor.read(cx).player_for_test()));
            // Near misses never edit a cell: a quick second press on the
            // player (a double click), and a press just below it.
            let editing = |cx: &mut AsyncApp| cx.update(|cx| editor.read(cx).cell_selection_for_test()).is_some();
            let click = |x: f64, y: f64, clicks: isize| {
                mac::send_mouse_clicks(ns_window, mac::MouseKind::Down, x, y, 0, clicks);
                mac::send_mouse_clicks(ns_window, mac::MouseKind::Up, x, y, 0, clicks);
                frame();
            };
            click(x, y, 1);
            click(x, y, 2);
            let playing = cx.update(|cx| editor.read(cx).player_for_test()).map(|p| p.1);
            let ok = !editing(cx) && playing == Some(false);
            log::info!(
                "embeds: {} a double click on the player plays and pauses it without editing (playing {playing:?})",
                if ok { "PASS" } else { "FAIL" }
            );
            // The cell steps need the player in a table row.
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            let row_start = text[..source.start as usize].rfind('\n').map_or(0, |i| i + 1);
            if !text[row_start..].trim_start().starts_with('|') {
                return;
            }
            // The pill is 54px tall around the button's row.
            let below = y + 27. + 4.;
            click(x + 40., below, 1);
            log::info!("embeds: {} a press just below the player doesn't edit its cell", if editing(cx) { "FAIL" } else { "PASS" });
            click(x + 40., below, 2);
            log::info!("embeds: {} a double click beside the player still edits its cell", if editing(cx) { "PASS" } else { "FAIL" });
        }
        "reload" => {
            // Replace the first embed's picture on disk (only in a scratch
            // vault under the temporary directory) and wait for the reload.
            let vault = std::env::var_os("NOTOLIBRA_VAULT")
                .map(std::path::PathBuf::from)
                .filter(|v| v.starts_with(std::env::temp_dir()) || v.starts_with("/tmp"));
            let Some(vault) = vault else {
                log::info!("embeds: reload needs a scratch NOTOLIBRA_VAULT under the temporary directory");
                return;
            };
            let before = embeds.first().map(|e| e.1);
            let _ = std::fs::copy(vault.join("Assets/wide.png"), vault.join("Assets/landscape.png"));
            let mut after = before;
            for _ in 0..40 {
                timer(100).await;
                frame();
                after = cx.update(|cx| editor.read(cx).embeds_for_test()).first().map(|e| e.1);
                if after != before {
                    break;
                }
            }
            log::info!("embeds: after the file changed on disk, the first embed went from {before:?} to {after:?}");
            settle().await;
            repaint(cx);
            settle().await;
            save("embeds-reload.png");
        }
        other => log::info!("embeds: unknown check {other}"),
    }
}

/// The editor check's starting note: a heading, a paragraph, a list and
/// some inline formatting.
pub const EDITOR_TEST_NOTE: &str =
    "# Heading\n\nA paragraph with **bold**, *italic*, `code` and a [[Wiki link]].\n\n- first\n- second\n    - nested\n\n> quoted\n";

/// Types into the note editor with real key events (through AppKit, gpui's
/// key bindings and the platform input handler), clicks, and checks the
/// text and caret. Logs `editor:` lines; saves a picture to `path`.
pub async fn editor_test(editor: Entity<crate::editor::NoteEditor>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    timer(500).await;
    let note = std::env::var("NOTOLIBRA_EDITOR_FILE")
        .ok()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .unwrap_or_else(|| EDITOR_TEST_NOTE.to_owned());
    // Embeds load relative to the file, in NOTOLIBRA_VAULT or its folder.
    let media = std::env::var_os("NOTOLIBRA_EDITOR_FILE").map(std::path::PathBuf::from).and_then(|file| {
        let vault = std::env::var_os("NOTOLIBRA_VAULT")
            .map(std::path::PathBuf::from)
            .filter(|vault| file.starts_with(vault))
            .or_else(|| file.parent().map(|dir| dir.to_path_buf()))?;
        let note = file.strip_prefix(&vault).ok()?.to_string_lossy().into_owned();
        Some((vault, note))
    });
    cx.update(|cx| {
        editor.update(cx, |editor, cx| {
            if let Some((vault, note)) = media.clone() {
                editor.set_media_source(vault, note);
            }
            editor.set_text(note.clone(), cx)
        })
    });
    let ns_window = window
        .update(cx, |_, window, cx| {
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    #[cfg(target_os = "macos")]
    if let Some(steps) = std::env::var("NOTOLIBRA_EDITOR_FUZZ").ok().and_then(|s| s.parse::<usize>().ok()) {
        editor_fuzz(editor, ns_window as *mut _, steps, cx).await;
        return;
    }
    #[cfg(target_os = "macos")]
    if std::env::var_os("NOTOLIBRA_EDITOR_LIST_KEYS").is_some() {
        // Bullets typed through real key events: the bare-marker separator
        // and Logseq's Enter, Tab and Shift-Tab (editor_core's
        // tests/bare_marker.rs and tests/outliner.rs have the rules).
        // Each case: a document with `‸` for the caret, a fold to collapse
        // first, the keys, and the text expected (`‸` for the caret), or
        // with `~` a fragment the text must contain.
        let w = ns_window as *mut _;
        const SHIFT: usize = mac::SHIFT;
        let big = format!("# Note\n\nSome text here.\n\n- one\n- two‸\n    - nested\n\nAfter.\n{}", "Paragraph line.\n\n".repeat(200));
        let (dash, space, enter, tab, bracket) = ((27u16, "-", 0usize), (49, " ", 0), (36, "\r", 0), (48, "\t", 0), (33, "[", 0));
        let shift_tab = (48u16, "\t", SHIFT);
        let letter = |c: &'static str| {
            (
                match c {
                    "a" => 0u16,
                    "b" => 11,
                    _ => 8,
                },
                c,
                0usize,
            )
        };
        let cases: Vec<(&str, String, Option<&str>, Vec<(u16, &str, usize)>, String)> = vec![
            ("dash a", "‸".into(), None, vec![dash, letter("a")], "- a‸".into()),
            ("dash space a", "‸".into(), None, vec![dash, space, letter("a")], "- a‸".into()),
            ("dash [[", "‸".into(), None, vec![dash, bracket, bracket], "- [[‸]]".into()),
            ("dash space [[", "‸".into(), None, vec![dash, space, bracket, bracket], "- [[‸]]".into()),
            ("dash backtick", "‸".into(), None, vec![dash, (50, "`", 0)], "- `‸`".into()),
            ("leaf: enter b", "- a‸\n- c".into(), None, vec![enter, letter("b")], "- a\n- b‸\n- c".into()),
            ("parent: enter b is its first child", "- a‸\n  - c".into(), None, vec![enter, letter("b")], "- a\n  - b‸\n  - c".into()),
            (
                "collapsed parent: enter b after its subtree",
                "- a‸\n  - c\n- d".into(),
                Some("a"),
                vec![enter, letter("b")],
                "- a\n  - c\n- b‸\n- d".into(),
            ),
            ("split in a parent", "- ab‸c\n  - d".into(), None, vec![enter], "- ab\n  - ‸c\n  - d".into()),
            ("start of text: item above", "- ‸ab".into(), None, vec![enter], "- \n- ‸ab".into()),
            ("empty last child: enter outdents", "- a\n  - ‸".into(), None, vec![enter], "- a\n- ‸".into()),
            ("empty child with siblings: new sibling", "- a\n  - ‸\n  - c".into(), None, vec![enter], "- a\n  - \n  - ‸\n  - c".into()),
            ("empty top level: ends the list", "- a\n- ‸".into(), None, vec![enter], "- a\n\n‸".into()),
            ("tab: last child of the item above", "- a\n  - x\n- b‸".into(), None, vec![tab], "- a\n  - x\n  - b‸".into()),
            ("tab: first item stays", "- a‸\n- b".into(), None, vec![tab], "- a‸\n- b".into()),
            (
                "tab into a collapsed item unfolds it",
                "- a\n  - x\n- b‸".into(),
                Some("a"),
                vec![tab, letter("c")],
                "- a\n  - x\n  - bc‸".into(),
            ),
            (
                "shift-tab: following siblings become children",
                "- p\n  - a‸\n  - b".into(),
                None,
                vec![shift_tab],
                "- p\n- a‸\n  - b".into(),
            ),
            (
                "enter then tab then shift-tab",
                "- a‸".into(),
                None,
                vec![enter, tab, letter("b"), enter, shift_tab, letter("c")],
                "- a\n  - b\n- c‸".into(),
            ),
            ("numbers: enter renumbers", "1. a‸\n2. c".into(), None, vec![enter, letter("b")], "1. a\n2. b‸\n3. c".into()),
            ("long note: parent's first child", big.clone(), None, vec![enter, letter("b")], "~- two\n    - b\n    - nested\n".into()),
        ];
        let (mut passed, mut failed) = (0, Vec::new());
        for (label, doc, fold, keys, expected) in cases {
            let caret = doc.find('‸').unwrap_or(doc.len());
            let doc = doc.replace('‸', "");
            cx.update(|cx| editor.update(cx, |editor, cx| editor.set_text(doc.clone(), cx)));
            mac::draw_frame(w);
            cx.update(|cx| editor.update(cx, |editor, cx| editor.select_for_test(caret as u32, caret as u32, cx)));
            mac::draw_frame(w);
            if let Some(fold) = fold {
                let folded = cx.update(|cx| editor.update(cx, |editor, cx| editor.fold_for_test(fold, cx)));
                mac::draw_frame(w);
                if !folded {
                    failed.push(format!("{label}: no fold {fold:?}"));
                    continue;
                }
                cx.update(|cx| editor.update(cx, |editor, cx| editor.select_for_test(caret as u32, caret as u32, cx)));
                mac::draw_frame(w);
            }
            for (code, text, modifiers) in keys {
                mac::post_key_with(w, code, text, modifiers);
                mac::draw_frame(w);
            }
            timer(30).await;
            let (mut text, head) = cx.update(|cx| {
                let editor = editor.read(cx);
                (editor.text().to_owned(), editor.selection().head as usize)
            });
            let mut ok = match expected.strip_prefix('~') {
                Some(fragment) => text.contains(fragment),
                None => {
                    text.insert(head.min(text.len()), '‸');
                    text == expected
                }
            };
            if label.contains("unfolds") {
                ok &= cx.update(|cx| editor.read(cx).collapsed_for_test("a")) == Some(false);
            } else if let Some(fold) = fold {
                ok &= cx.update(|cx| editor.read(cx).collapsed_for_test(fold)) == Some(true);
            }
            if ok {
                passed += 1;
                log::info!("list keys: PASS {label}");
            } else {
                let shown: String = text.chars().take(120).collect();
                log::error!("list keys: FAIL {label}: {shown:?}, expected {expected:?}");
                failed.push(label.to_string());
            }
        }
        // A space after a bare `-` visibly makes the bullet: the `-` shows
        // as itself, and the space moves the caret to the bullet's text.
        cx.update(|cx| editor.update(cx, |editor, cx| editor.set_text(String::new(), cx)));
        mac::draw_frame(w);
        let mut xs = Vec::new();
        for (code, text, modifiers) in [dash, space, letter("a")] {
            mac::post_key_with(w, code, text, modifiers);
            mac::draw_frame(w);
            xs.push(cx.update(|cx| editor.read(cx).caret_x_for_test()).unwrap_or(0.));
            if std::env::var_os("NOTOLIBRA_EDITOR_LIST_SHOTS").is_some() {
                for _ in 0..3 {
                    timer(200).await;
                    cx.update(|cx| editor.update(cx, |_, cx| cx.notify()));
                    mac::draw_frame(w);
                }
                let _ = mac::save_window_png(w, &path.with_extension(format!("{}.png", xs.len())));
            }
        }
        let text = cx.update(|cx| editor.read(cx).text().to_owned());
        mac::draw_frame(w);
        if text == "- a" && xs[1] > xs[0] + 4. && xs[2] > xs[1] {
            passed += 1;
            log::info!("list keys: PASS the space after a bare dash moves the caret ({xs:?})");
        } else {
            log::error!("list keys: FAIL the space after a bare dash: {text:?}, caret x {xs:?}");
            failed.push("space after a bare dash".into());
        }
        // The `[[` picker never covers the line being typed: below it near
        // the top, above it at the bottom of the window.
        if std::env::var_os("NOTOLIBRA_EDITOR_LIST_SHOTS").is_some() {
            let long: String = (1..=80).map(|n| format!("- line {n}\n")).collect::<String>() + "- ";
            for (name, doc, scroll) in [("popup-bottom", long.clone(), 100000.), ("popup-top", "- ".to_owned(), 0.)] {
                cx.update(|cx| editor.update(cx, |editor, cx| editor.set_text(doc.clone(), cx)));
                mac::draw_frame(w);
                cx.update(|cx| {
                    editor.update(cx, |editor, cx| {
                        editor.select_for_test(doc.len() as u32, doc.len() as u32, cx);
                        editor.scroll_to_for_test(gpui::px(scroll), cx);
                    })
                });
                for (code, text, modifiers) in [bracket, bracket, letter("a")] {
                    mac::post_key_with(w, code, text, modifiers);
                    mac::draw_frame(w);
                }
                for _ in 0..3 {
                    timer(200).await;
                    cx.update(|cx| editor.update(cx, |_, cx| cx.notify()));
                    mac::draw_frame(w);
                }
                let _ = mac::save_window_png(w, &path.with_extension(format!("{name}.png")));
            }
        }
        // Bullet focus: Enter in a focused leaf opens its first child, inside
        // the focused branch.
        cx.update(|cx| editor.update(cx, |editor, cx| editor.set_text("- a\n- b".into(), cx)));
        mac::draw_frame(w);
        let focused = cx.update(|cx| editor.update(cx, |editor, cx| editor.focus_for_test("a", cx)));
        mac::draw_frame(w);
        cx.update(|cx| editor.update(cx, |editor, cx| editor.select_for_test(3, 3, cx)));
        mac::draw_frame(w);
        for (code, text, modifiers) in [enter, letter("c")] {
            mac::post_key_with(w, code, text, modifiers);
            mac::draw_frame(w);
        }
        let text = cx.update(|cx| editor.read(cx).text().to_owned());
        if focused && text == "- a\n  - c\n- b" {
            passed += 1;
            log::info!("list keys: PASS focused leaf: enter opens its first child");
        } else {
            log::error!("list keys: FAIL focused leaf: focused {focused}, {text:?}");
            failed.push("focused leaf".into());
        }
        log::info!("list keys: {passed} passed, {} failed {failed:?}", failed.len());
        return;
    }
    #[cfg(target_os = "macos")]
    if std::env::var_os("NOTOLIBRA_EDITOR_VIEW").is_some() {
        // Just show the note, unfocused (as a reference picture), in the view
        // `NOTOLIBRA_EDITOR_MODE` names (live, reading or source).
        let mode = match std::env::var("NOTOLIBRA_EDITOR_MODE").as_deref() {
            Ok("reading") => crate::editor::ViewMode::Reading,
            Ok("source") => crate::editor::ViewMode::Source,
            _ => crate::editor::ViewMode::Live,
        };
        cx.update(|cx| editor.update(cx, |editor, cx| editor.set_mode(mode, cx)));
        // Draw once so folds exist, then collapse any named in NOTOLIBRA_EDITOR_FOLD.
        mac::draw_frame(ns_window as *mut _);
        if let Ok(label) = std::env::var("NOTOLIBRA_EDITOR_FOCUS") {
            let found = cx.update(|cx| editor.update(cx, |editor, cx| editor.focus_for_test(&label, cx)));
            log::info!("editor: focused {label:?}: {found}");
            if std::env::var_os("NOTOLIBRA_EDITOR_FOCUS_KEYS").is_some() {
                // Up arrows can't leave the focused branch; typing lands in it.
                mac::draw_frame(ns_window as *mut _);
                for _ in 0..4 {
                    mac::post_key(ns_window as *mut _, true, 126, "\u{F700}");
                    mac::post_key(ns_window as *mut _, false, 126, "\u{F700}");
                    mac::draw_frame(ns_window as *mut _);
                }
                mac::post_key(ns_window as *mut _, true, 6, "Z");
                mac::post_key(ns_window as *mut _, false, 6, "Z");
                timer(100).await;
                mac::draw_frame(ns_window as *mut _);
                let text = cx.update(|cx| editor.read(cx).text().to_owned());
                let line = text.lines().find(|l| l.contains('Z')).unwrap_or("");
                log::info!("editor: after Up×4 and Z in focus, the Z is on {line:?}");
            }
        }
        if let Ok(labels) = std::env::var("NOTOLIBRA_EDITOR_FOLD") {
            for label in labels.split('|') {
                let found = cx.update(|cx| editor.update(cx, |editor, cx| editor.fold_for_test(label, cx)));
                log::info!("editor: collapsed {label:?}: {found}");
            }
        }
        let ns_window = ns_window as *mut _;
        if let Ok(label) = std::env::var("NOTOLIBRA_EDITOR_GUIDE") {
            // Click a list guide to fold the item, as `foldGuideAt` does.
            // (Synthetic mouse-moved events don't reach an off-screen window,
            // so the hover picture shows no highlight.)
            mac::draw_frame(ns_window);
            let guide = cx.update(|cx| editor.read(cx).guide_for_test(&label));
            if let Some((at, collapsed)) = guide {
                let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
                mac::send_mouse(ns_window, mac::MouseKind::Moved, x + 3., y);
                mac::draw_frame(ns_window);
                let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-guide-hover.png"));
                mac::send_mouse(ns_window, mac::MouseKind::Down, x + 3., y);
                mac::send_mouse(ns_window, mac::MouseKind::Up, x + 3., y);
                mac::draw_frame(ns_window);
                let after = cx.update(|cx| editor.read(cx).guide_for_test(&label)).map(|g| g.1);
                log::info!("editor: guide of {label:?} at {at:?}: collapsed {collapsed} -> {after:?}");
            } else {
                log::info!("editor: no guide for {label:?}");
            }
        }
        let ns_window = ns_window as *mut _;
        if std::env::var_os("NOTOLIBRA_EDITOR_MULTI").is_some() {
            // Click before "first", Cmd-click before "second", type X: both
            // carets insert it. Then right-click "nested" for the context menu.
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            let at = |cx: &mut AsyncApp, word: &str| {
                let pos = text.find(word).unwrap_or(0) as u32;
                let p = cx.update(|cx| editor.read(cx).point_for_test(pos)).unwrap_or_default();
                (f64::from(f32::from(p.x)) + 1., f64::from(f32::from(p.y)) + 8.)
            };
            let (x1, y1) = at(cx, "first");
            let (x2, y2) = at(cx, "second");
            mac::send_mouse(ns_window, mac::MouseKind::Down, x1, y1);
            mac::send_mouse(ns_window, mac::MouseKind::Up, x1, y1);
            mac::draw_frame(ns_window);
            mac::send_mouse_with(ns_window, mac::MouseKind::Down, x2, y2, mac::CMD);
            mac::send_mouse_with(ns_window, mac::MouseKind::Up, x2, y2, mac::CMD);
            mac::draw_frame(ns_window);
            mac::post_key(ns_window, true, 7, "X");
            mac::post_key(ns_window, false, 7, "X");
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-multi.png"));
            let after = cx.update(|cx| editor.read(cx).text().to_owned());
            log::info!("editor: multiple carets typed X: {} {}", after.contains("- Xfirst"), after.contains("- Xsecond"));
            let text = after;
            let at = |cx: &mut AsyncApp, word: &str| {
                let pos = text.find(word).unwrap_or(0) as u32;
                let p = cx.update(|cx| editor.read(cx).point_for_test(pos)).unwrap_or_default();
                (f64::from(f32::from(p.x)) + 1., f64::from(f32::from(p.y)) + 8.)
            };
            let (x3, y3) = at(cx, "nested");
            // AppKit's synthetic mouse events can't carry the right button
            // (gpui reads `buttonNumber`), so the press goes to gpui directly.
            let press = |button_down: bool| {
                let position = gpui_kit::point(gpui_kit::px((x3 + 10.) as f32), gpui_kit::px(y3 as f32));
                let event = if button_down {
                    gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                        button: gpui_kit::MouseButton::Right,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    })
                } else {
                    gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                        button: gpui_kit::MouseButton::Right,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                    })
                };
                event
            };
            let _ = window.update(cx, |_, window, cx| {
                window.dispatch_event(press(true), cx);
                window.dispatch_event(press(false), cx);
            });
            let (landed, target) = cx.update(|cx| editor.read(cx).menu_for_test());
            log::info!("editor: right-click at {landed:?} on {target:?}");
            timer(100).await;
            mac::draw_frame(ns_window);
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-menu.png"));
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_COPYBLOCK").is_some() {
            // "Copy block" on the "second" item and as a quote of the
            // paragraph (the clipboard itself is left alone).
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            let at = text.find("second").unwrap_or(0);
            let para = text.find("A paragraph").unwrap_or(0);
            let (reference, quote, after) = cx.update(|cx| {
                editor.update(cx, |editor, cx| {
                    let reference = editor.block_copy_text(at, None, note_model::blocks::ReferenceKind::Reference, cx);
                    let quote = editor.block_copy_text(para, None, note_model::blocks::ReferenceKind::Quote, cx);
                    (reference, quote, editor.text().to_owned())
                })
            });
            log::info!("editor: copy block reference {reference:?}; quote {quote:?}");
            log::info!("editor: note now:\n{after}");
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_SEARCH").is_some() {
            // Cmd-F, type "e", Enter twice: the second match is selected and
            // every match in view is tinted; then Escape closes the panel.
            mac::draw_frame(ns_window);
            let key = |code: u16, chars: &str| {
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
                mac::draw_frame(ns_window);
            };
            mac::post_key_with(ns_window, 3, "f", mac::CMD);
            timer(100).await;
            mac::draw_frame(ns_window);
            for (code, ch) in [(14u16, "e")] {
                key(code, ch);
            }
            timer(100).await;
            key(36, "\r");
            key(36, "\r");
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-search.png"));
            let (text, sel) = cx.update(|cx| {
                let editor = editor.read(cx);
                (editor.text().to_owned(), editor.selection_for_test())
            });
            log::info!("editor: search selected {:?} at {sel:?}", &text[sel.0 as usize..sel.1 as usize]);
            key(53, "\u{1b}");
            timer(100).await;
            mac::draw_frame(ns_window);
            let open = cx.update(|cx| editor.read(cx).search_open_for_test());
            log::info!("editor: after Escape the panel is open: {open}");
            return;
        }
        if let Ok(label) = std::env::var("NOTOLIBRA_EDITOR_CHEVRON") {
            // Three quick clicks on a fold chevron (AppKit counts 1, 2, 3):
            // each toggles the fold, and nothing gets selected.
            mac::draw_frame(ns_window);
            for clicks in 1..=3isize {
                let Some((at, _)) = cx.update(|cx| editor.read(cx).chevron_for_test(&label)) else {
                    log::info!("editor: no chevron for {label:?}");
                    return;
                };
                let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
                mac::send_mouse_clicks(ns_window, mac::MouseKind::Down, x, y, 0, clicks);
                mac::send_mouse_clicks(ns_window, mac::MouseKind::Up, x, y, 0, clicks);
                mac::draw_frame(ns_window);
                let (collapsed, sel) = cx.update(|cx| {
                    let editor = editor.read(cx);
                    (editor.chevron_for_test(&label).map(|c| c.1), editor.selection_for_test())
                });
                log::info!("editor: chevron click {clicks}: collapsed {collapsed:?}, selection {sel:?}");
            }
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_LOST_PRESS").is_some() {
            // A press on the page whose release never arrives, then a click in
            // the note: the click must reach the note.
            timer(1500).await;
            mac::draw_frame(ns_window);
            mac::send_mouse(ns_window, mac::MouseKind::Down, 1100., 500.);
            mac::draw_frame(ns_window);
            mac::send_mouse(ns_window, mac::MouseKind::Moved, 500., 400.);
            mac::draw_frame(ns_window);
            timer(50).await;
            mac::draw_frame(ns_window);
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            let target = text.find("second").unwrap_or(0) as u32 + 2;
            let at = cx.update(|cx| editor.read(cx).point_for_test(target)).unwrap_or_default();
            let (x, y) = (f64::from(f32::from(at.x)), f64::from(f32::from(at.y)) + 8.);
            let before = cx.update(|cx| editor.read(cx).selection_for_test());
            mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
            mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
            mac::draw_frame(ns_window);
            let after = cx.update(|cx| editor.read(cx).selection_for_test());
            log::info!("editor: click in the note after a lost page release: caret {before:?} -> {after:?} (expected near {target})");
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_MATH").is_some() {
            // The math aids with real keys: `$` pairs, `a/` makes a fraction
            // whose fields Tab walks, `sq` expands, `x2` subscripts, and Tab
            // leaves the braces and the closing `$`.
            let end = cx.update(|cx| editor.read(cx).text().len() as u32);
            cx.update(|cx| editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx)));
            let key = |code: u16, chars: &str| {
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
                mac::draw_frame(ns_window);
            };
            let keys: &[(u16, &str)] = &[
                (36, "\r"),
                (36, "\r"),
                (21, "$"),
                (0, "a"),
                (44, "/"),
                (11, "b"),
                (48, "\t"),
                (1, "s"),
                (12, "q"),
                (7, "x"),
                (19, "2"),
                (48, "\t"),
                (48, "\t"),
            ];
            for &(code, ch) in keys {
                key(code, ch);
            }
            timer(100).await;
            mac::draw_frame(ns_window);
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            log::info!("editor: math typing gave {:?}", text.lines().last().unwrap_or(""));
            // `\fr` in math opens the command list; Enter takes `\frac`.
            for &(code, ch) in &[(123u16, "\u{F702}"), (123, "\u{F702}"), (49, " "), (42, "\\"), (3, "f"), (15, "r")] {
                key(code, ch);
            }
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-math.png"));
            key(36, "\r");
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            log::info!("editor: after \\fr Enter: {:?}", text.lines().last().unwrap_or(""));
            // Inside the formula, after the 180 ms pause: the typeset preview.
            key(18, "1");
            timer(400).await;
            mac::draw_frame(ns_window);
            timer(50).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-math-preview.png"));
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_SLASH").is_some() {
            // Type `/cod` at the end of the note: the command menu narrows to
            // "Code block"; Enter inserts the fence with the caret inside.
            let end = cx.update(|cx| editor.read(cx).text().len() as u32);
            cx.update(|cx| editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx)));
            let key = |code: u16, chars: &str| {
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
                mac::draw_frame(ns_window);
            };
            for (code, ch) in [(36u16, "\r"), (36, "\r"), (44, "/"), (8, "c"), (31, "o"), (2, "d")] {
                key(code, ch);
            }
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-slash.png"));
            key(36, "\r");
            key(7, "x");
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            let tail: Vec<&str> = text.lines().rev().take(4).collect();
            log::info!("editor: after /cod Enter x, last lines (reversed): {tail:?}");
            return;
        }
        if let Ok(query) = std::env::var("NOTOLIBRA_EDITOR_BLOCKS") {
            // The block chooser with real keys, in a vault of two notes
            // (`NOTOLIBRA_VAULT`, with `NOTOLIBRA_EDITOR_FILE` one of them):
            // `((` at the end of the note opens it, the query goes to its
            // search field, Enter references the first result. Logs the
            // inserted line and the id lines of the vault's notes.
            let end = cx.update(|cx| editor.read(cx).text().len() as u32);
            cx.update(|cx| editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx)));
            let key = |code: u16, chars: &str| {
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
                mac::draw_frame(ns_window);
            };
            for (code, ch) in [(36u16, "\r"), (25, "("), (25, "(")] {
                key(code, ch);
            }
            let open = cx.update(|cx| editor.read(cx).block_chooser().is_some());
            log::info!("editor: blocks: chooser open after (( : {open}");
            for ch in query.chars() {
                let (code, text) = key_for(ch);
                key(code, &text);
            }
            // The 80 ms debounce and the index build.
            for _ in 0..40 {
                timer(50).await;
                mac::draw_frame(ns_window);
                let busy = cx.update(|cx| editor.read(cx).block_chooser().is_none_or(|p| p.read(cx).busy()));
                if !busy {
                    break;
                }
            }
            timer(100).await;
            mac::draw_frame(ns_window);
            let hits: Vec<String> = cx.update(|cx| {
                editor
                    .read(cx)
                    .block_chooser()
                    .map_or(Vec::new(), |p| p.read(cx).hits().iter().map(|h| format!("{}: {}", h.path(), h.block().text)).collect())
            });
            log::info!("editor: blocks: query {query:?} gave {hits:?}");
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-blocks.png"));
            key(36, "\r");
            timer(100).await;
            mac::draw_frame(ns_window);
            let (text, vault) = cx.update(|cx| {
                let editor = editor.read(cx);
                (editor.text().to_owned(), editor.vault_root().map(|p| p.to_path_buf()))
            });
            let open = cx.update(|cx| editor.read(cx).block_chooser().is_some());
            let marked: Vec<&str> = text.lines().filter(|l| l.contains("[[") || l.contains(" ^")).collect();
            log::info!("editor: blocks: chooser open after Enter: {open}; note lines with markup or ids: {marked:?}");
            for entry in vault.and_then(|v| std::fs::read_dir(v).ok()).into_iter().flatten().flatten() {
                let disk = std::fs::read_to_string(entry.path()).unwrap_or_default();
                let ids: Vec<&str> = disk.lines().filter(|l| l.contains(" ^")).collect();
                log::info!("editor: blocks: {} id lines on disk: {ids:?}", entry.file_name().to_string_lossy());
            }
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_REMINDER").is_some() {
            // Reminders with real keys at the end of the note: `@rem` offers
            // Reminder; Enter writes `@reminder `; typing a time previews it;
            // Enter commits it. Then a draft committed by leaving its line, and
            // one Escape keeps as text.
            let end = cx.update(|cx| editor.read(cx).text().len() as u32);
            cx.update(|cx| editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx)));
            let key = |code: u16, chars: &str| {
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
                mac::draw_frame(ns_window);
            };
            // US key codes, for the characters typed here.
            let code_of = |c: char| -> u16 {
                let codes = "asdfhgzxcv\0bqweryt123465=97-80]ou[ip\0lj'k;\\,/nm.";
                match c {
                    ' ' => 49,
                    '@' => 19,
                    '\n' => 36,
                    _ => codes.chars().position(|k| k == c).map_or(0, |i| i as u16),
                }
            };
            let type_text = |text: &str| {
                for c in text.chars() {
                    key(code_of(c), &if c == '\n' { "\r".to_string() } else { c.to_string() });
                }
            };
            let last_line = |cx: &mut AsyncApp, back: usize| {
                let text = cx.update(|cx| editor.read(cx).text().to_owned());
                text.lines().rev().nth(back).unwrap_or("").to_owned()
            };
            type_text("\n\n@rem");
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-reminder-menu.png"));
            key(36, "\r");
            log::info!("editor: reminder: after @rem Enter: {:?}", last_line(cx, 0));
            type_text("in 10 minutes check the oven");
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-reminder-compose.png"));
            key(36, "\r");
            timer(100).await;
            mac::draw_frame(ns_window);
            log::info!("editor: reminder: Enter committed {:?}", last_line(cx, 0));
            // A draft committed by leaving its line.
            type_text("\n@reminder tomorrow call the bank");
            key(126, "\u{F700}");
            timer(150).await;
            mac::draw_frame(ns_window);
            log::info!("editor: reminder: leaving the line committed {:?}", last_line(cx, 0));
            // Escape keeps the draft as text, even after leaving it.
            mac::post_key_with(ns_window, 125, "\u{F701}", mac::CMD);
            mac::draw_frame(ns_window);
            type_text("\n@reminder every day at 9am take vitamins");
            key(53, "\u{1b}");
            key(126, "\u{F700}");
            timer(150).await;
            mac::draw_frame(ns_window);
            log::info!("editor: reminder: after Escape and leaving, the line is {:?}", last_line(cx, 0));
            let _ = window.update(cx, |_, window, cx| window.blur(cx));
            mac::draw_frame(ns_window);
            timer(150).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-reminder-chips.png"));
            return;
        }
        // `NOTOLIBRA_EDITOR_TABLE_SHOT=<row>,<column>`: a picture with that
        // cell of the first table being edited (`editor-table-active.png`).
        if let Some((row, column)) = std::env::var("NOTOLIBRA_EDITOR_TABLE_SHOT").ok().and_then(|v| {
            let (r, c) = v.split_once(',')?;
            Some((r.parse::<usize>().ok()?, c.parse::<usize>().ok()?))
        }) {
            cx.update(|cx| editor.update(cx, |editor, cx| editor.activate_cell_for_test(row, column, cx)));
            for _ in 0..4 {
                mac::draw_frame(ns_window);
                timer(40).await;
            }
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-table-active.png"));
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_TABLE_SCROLL").is_some() {
            // A table wider than the note scrolls sideways under a wheel
            // with sideways motion, and the page still scrolls under one
            // without (`editor::blocks::TableScroll`). Logs where row 1's
            // first and last cells are drawn before and after each.
            use gpui_kit::gpui::{PlatformInput, ScrollDelta, ScrollWheelEvent, TouchPhase};
            let cell_x = |cx: &mut AsyncApp, column: usize| {
                cx.update(|cx| editor.read(cx).table_cell_points_for_test(1, column).map(|(start, _, _)| start))
            };
            let last = cx.update(|cx| editor.read(cx).table_columns_for_test()).unwrap_or(1).saturating_sub(1);
            let before = (cell_x(cx, 0), cell_x(cx, last));
            let Some(at) = before.0 else {
                log::info!("editor: table scroll: FAIL no table");
                return;
            };
            let wheel = |cx: &mut AsyncApp, delta: Point<Pixels>| {
                let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(delta),
                    modifiers: Default::default(),
                    touch_phase: TouchPhase::Moved,
                });
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(event, cx);
                });
                mac::draw_frame(ns_window);
            };
            wheel(cx, point(px(-300.), px(0.)));
            timer(100).await;
            mac::draw_frame(ns_window);
            let after = (cell_x(cx, 0), cell_x(cx, last));
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-table-scrolled.png"));
            let moved = before.0.zip(after.0).map(|(b, a)| f32::from(b.x - a.x));
            log::info!(
                "editor: table scroll: first cell {:?} -> {:?}, last cell {:?} -> {:?}; moved {moved:?} px left",
                before.0,
                after.0,
                before.1,
                after.1
            );
            let ok = moved.is_some_and(|m| m > 50.) && before.0.map(|b| b.y) == after.0.map(|a| a.y);
            log::info!("editor: table scroll sideways: {}", if ok { "PASS" } else { "FAIL" });
            wheel(cx, point(px(0.), px(-200.)));
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-table-scrolled-down.png"));
            let down = cell_x(cx, 0);
            let page = after.0.zip(down).map(|(a, d)| f32::from(a.y - d.y));
            log::info!(
                "editor: table scroll vertical wheel over the table moves the page {page:?} px: {}",
                if page.is_some_and(|p| p > 50.) { "PASS" } else { "FAIL" }
            );
            return;
        }
        if std::env::var_os("NOTOLIBRA_EDITOR_CELL").is_some() {
            // Edit table cells in place with real keys.
            let found = cx.update(|cx| editor.update(cx, |editor, cx| editor.activate_cell_for_test(1, 1, cx)));
            mac::draw_frame(ns_window);
            let key = |code: u16, chars: &str| {
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
                mac::draw_frame(ns_window);
            };
            let dump = |cx: &mut AsyncApp, label: &str| {
                let text = cx.update(|cx| editor.read(cx).text().to_owned());
                log::info!("editor: {label}:\n{}", text.lines().take(6).collect::<Vec<_>>().join("\n"));
            };
            dump(cx, "before typing");
            key(49, " ");
            dump(cx, "after a space");
            for (code, ch) in [(31u16, "o"), (40, "k")] {
                key(code, ch);
            }
            dump(cx, "after ' ok'");
            key(48, "\t");
            for (code, ch) in [(7u16, "x"), (42, "|"), (16, "y")] {
                key(code, ch);
            }
            // Enter on the last row adds a row.
            key(36, "\r");
            key(36, "\r");
            timer(100).await;
            mac::draw_frame(ns_window);
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-cell.png"));
            key(53, "\u{1b}");
            let text = cx.update(|cx| editor.read(cx).text().to_owned());
            let table: Vec<&str> = text.lines().filter(|l| l.starts_with('|')).collect();
            log::info!("editor: cell editing (activated {found}), table now:\n{}", table.join("\n"));
            return;
        }
        let _ = window.update(cx, |_, window, cx| window.blur(cx));
        mac::draw_frame(ns_window);
        timer(300).await;
        mac::draw_frame(ns_window);
        // Embeds load in the background: wait (up to 3 s) until they have.
        for _ in 0..60 {
            if !cx.update(|cx| editor.read(cx).media_loading()) {
                break;
            }
            timer(50).await;
            mac::draw_frame(ns_window);
        }
        mac::draw_frame(ns_window);
        // `NOTOLIBRA_EDITOR_TABLE_LINK=1`: a click on a link in a table cell
        // follows it instead of editing the cell (`TableEditor`).
        if std::env::var_os("NOTOLIBRA_EDITOR_TABLE_LINK").is_some() {
            let (link, _) = cx.update(|cx| editor.read(cx).table_link_for_test());
            let Some((at, target)) = link else {
                log::error!("editor: table link: no link in a table on screen");
                return;
            };
            let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
            let sink = opened.clone();
            let _subscription = cx.update(|cx| {
                cx.subscribe(&editor, move |_, event: &crate::editor::EditorEvent, _| {
                    if let crate::editor::EditorEvent::OpenLink { target, .. } = event {
                        sink.borrow_mut().push(target.clone());
                    }
                })
            });
            mac::send_mouse(ns_window, mac::MouseKind::Down, f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
            mac::send_mouse(ns_window, mac::MouseKind::Up, f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
            for _ in 0..4 {
                mac::draw_frame(ns_window);
                timer(30).await;
            }
            let (_, editing) = cx.update(|cx| editor.read(cx).table_link_for_test());
            log::info!("editor: table link: clicked {target:?}; opened {:?}; editing a cell: {editing}", opened.borrow());
            return;
        }
        // `NOTOLIBRA_EDITOR_CELL_SELECT=1`: in the first table, a drag across
        // a body cell's text selects it, and a double click selects a word.
        if std::env::var_os("NOTOLIBRA_EDITOR_CELL_SELECT").is_some() {
            let frames = || async {
                for _ in 0..3 {
                    mac::draw_frame(ns_window);
                    timer(30).await;
                }
            };
            let Some((from, to, text)) = cx.update(|cx| editor.read(cx).table_cell_points_for_test(1, 0)) else {
                log::error!("editor: cell select: FAIL no table cell on screen");
                return;
            };
            let f = |p: Point<Pixels>| (f64::from(f32::from(p.x)), f64::from(f32::from(p.y)));
            let ((x0, y0), (x1, y1)) = (f(from), f(to));
            mac::send_mouse(ns_window, mac::MouseKind::Down, x0, y0);
            frames().await;
            for step in 1..=4 {
                let t = f64::from(step) / 4.;
                mac::send_mouse(ns_window, mac::MouseKind::Dragged, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                frames().await;
            }
            mac::send_mouse(ns_window, mac::MouseKind::Up, x1, y1);
            frames().await;
            let selected = cx.update(|cx| editor.read(cx).cell_selection_for_test());
            let verdict = if selected.as_deref() == Some(text.as_str()) { "PASS" } else { "FAIL" };
            log::info!("editor: cell select: {verdict} a drag across a cell selects its text: {selected:?} (wanted {text:?})");
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-cell-select.png"));
            // A double click on the second body row's first word.
            let Some((from, _, text)) = cx.update(|cx| editor.read(cx).table_cell_points_for_test(2, 0)) else {
                log::error!("editor: cell select: FAIL no second body row");
                return;
            };
            let word = text.split_whitespace().next().unwrap_or("").to_owned();
            let (x, y) = f(from + point(px(3.), px(0.)));
            for clicks in 1..=2 {
                mac::send_mouse_clicks(ns_window, mac::MouseKind::Down, x, y, 0, clicks);
                frames().await;
                mac::send_mouse_clicks(ns_window, mac::MouseKind::Up, x, y, 0, clicks);
                frames().await;
            }
            let selected = cx.update(|cx| editor.read(cx).cell_selection_for_test());
            let verdict = if selected.as_deref() == Some(word.as_str()) { "PASS" } else { "FAIL" };
            log::info!("editor: cell select: {verdict} a double click in a cell selects its word: {selected:?} (wanted {word:?})");
            return;
        }
        // `NOTOLIBRA_EDITOR_CALLOUT=1`: a click on the first callout's title
        // reveals its source there, without moving the note's scroll.
        if std::env::var_os("NOTOLIBRA_EDITOR_CALLOUT").is_some() {
            // Scrolled down (`NOTOLIBRA_EDITOR_SCROLL`), so a jump shows.
            if let Some(y) = std::env::var("NOTOLIBRA_EDITOR_SCROLL").ok().and_then(|y| y.parse::<f32>().ok()) {
                cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(y), cx)));
                for _ in 0..3 {
                    mac::draw_frame(ns_window);
                    timer(30).await;
                }
            }
            let Some((at, expected)) = cx.update(|cx| editor.read(cx).callout_title_for_test()) else {
                log::error!("editor: callout: no callout on screen");
                return;
            };
            let before = cx.update(|cx| editor.read(cx).scroll_y());
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-callout.png"));
            mac::send_mouse(ns_window, mac::MouseKind::Down, f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
            mac::send_mouse(ns_window, mac::MouseKind::Up, f64::from(f32::from(at.x)), f64::from(f32::from(at.y)));
            for _ in 0..4 {
                mac::draw_frame(ns_window);
                timer(30).await;
            }
            let (head, after) = cx.update(|cx| (editor.read(cx).selection().head, editor.read(cx).scroll_y()));
            log::info!("editor: callout: caret {head} (expected {expected}), scroll {before:?} -> {after:?}");
            let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-callout-clicked.png"));
            return;
        }
        // Embeds: `NOTOLIBRA_EDITOR_SCROLL=<px>` scrolls first (nearby embeds
        // then load); `NOTOLIBRA_EDITOR_EMBEDS=resize|hover|play` interacts.
        if let Some(y) = std::env::var("NOTOLIBRA_EDITOR_SCROLL").ok().and_then(|y| y.parse::<f32>().ok()) {
            cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(y), cx)));
            for _ in 0..60 {
                mac::draw_frame(ns_window);
                timer(50).await;
                if !cx.update(|cx| editor.read(cx).media_loading()) {
                    break;
                }
            }
            // The window server's picture trails the last frame.
            for _ in 0..2 {
                timer(120).await;
                mac::draw_frame(ns_window);
            }
        }
        if let Ok(kind) = std::env::var("NOTOLIBRA_EDITOR_EMBEDS") {
            embed_test(&kind, editor, window, ns_window as usize, path, cx).await;
            return;
        }
        let _ = mac::save_window_png(ns_window, path);
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        let frame = || mac::draw_frame(ns_window);
        frame();
        timer(100).await;
        let key = |code: u16, chars: &str| {
            mac::post_key(ns_window, true, code, chars);
            mac::post_key(ns_window, false, code, chars);
            mac::draw_frame(ns_window);
        };
        let state = |cx: &mut AsyncApp| {
            cx.update(|cx| {
                let editor = editor.read(cx);
                (editor.text().to_owned(), editor.selection())
            })
        };
        // Cmd-Down to the end, then type a line.
        mac::post_key_with(ns_window, 125, "\u{F701}", mac::CMD);
        frame();
        for (code, ch) in [(4u16, "h"), (14, "e"), (37, "l"), (37, "l"), (31, "o")] {
            key(code, ch);
        }
        let (text, sel) = state(cx);
        log::info!("editor: typed at end: ends with {:?}, caret {} of {}", &text[text.len().saturating_sub(12)..], sel.head, text.len());
        // Backspace twice, then Enter and more text.
        key(51, "\u{7f}");
        key(51, "\u{7f}");
        key(36, "\r");
        for (code, ch) in [(17u16, "t"), (14, "e"), (1, "s"), (17, "t")] {
            key(code, ch);
        }
        let (text, sel) = state(cx);
        log::info!("editor: after backspace and enter: ends with {:?}, caret {}", &text[text.len().saturating_sub(12)..], sel.head);
        // Arrows: Up twice, Cmd-Left, then type.
        key(126, "\u{F700}");
        key(126, "\u{F700}");
        mac::post_key_with(ns_window, 123, "\u{F702}", mac::CMD);
        frame();
        key(7, "x");
        let (text, sel) = state(cx);
        let line_start = text[..sel.head as usize].rfind('\n').map(|i| i + 1).unwrap_or(0);
        log::info!("editor: after up up cmd-left x: line {:?}, caret {}", text[line_start..].lines().next().unwrap_or(""), sel.head);
        // Undo.
        mac::post_key_with(ns_window, 6, "z", mac::CMD);
        frame();
        let (text, _) = state(cx);
        log::info!("editor: after undo, the x is {}", if text.contains("xquoted") || text.contains("x>") { "still there" } else { "gone" });
        // Click at the start of the first paragraph's text.
        let origin = cx.update(|cx| editor.read(cx).text_origin_for_test());
        mac::send_mouse(ns_window, mac::MouseKind::Down, f64::from(origin.x) + 1., f64::from(origin.y) + 50.);
        mac::send_mouse(ns_window, mac::MouseKind::Up, f64::from(origin.x) + 1., f64::from(origin.y) + 50.);
        frame();
        let (_, sel) = state(cx);
        log::info!("editor: click near the paragraph start put the caret at {}", sel.head);
        // Markdown pairing through the real key path: a backtick pairs.
        mac::post_key_with(ns_window, 125, "\u{F701}", mac::CMD);
        key(36, "\r");
        key(50, "`");
        let (text, sel) = state(cx);
        log::info!(
            "editor: typed a backtick: line {:?}, caret before the closer: {}",
            text[..].lines().last().unwrap_or(""),
            text[sel.head as usize..].starts_with('`')
        );
        // IME: compose にほん, then commit 日本, as macOS's input method does.
        let composed = window
            .update(cx, |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    use gpui_kit::EntityInputHandler as _;
                    editor.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
                    editor.replace_and_mark_text_in_range(None, "にほ", Some(2..2), window, cx);
                    editor.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx);
                    let marked = editor.marked_text_range(window, cx);
                    editor.replace_text_in_range(None, "日本", window, cx);
                    let after = editor.marked_text_range(window, cx);
                    (marked, after)
                })
            })
            .ok();
        mac::draw_frame(ns_window);
        let (text, _) = state(cx);
        log::info!(
            "editor: IME composed (marked while composing {:?}, after commit {:?}), last line {:?}",
            composed.as_ref().map(|c| c.0.clone()),
            composed.as_ref().map(|c| c.1.clone()),
            text.lines().last().unwrap_or("")
        );
        mac::post_key_with(ns_window, 6, "z", mac::CMD);
        mac::draw_frame(ns_window);
        let (text, _) = state(cx);
        log::info!("editor: one undo after IME leaves last line {:?}", text.lines().last().unwrap_or(""));
        // `[[` completion: type [[w, see the picker, press Enter.
        key(36, "\r");
        key(36, "\r");
        key(33, "[");
        key(33, "[");
        key(13, "w");
        let rows = cx.update(|cx| editor.read(cx).completion_rows_for_test());
        log::info!("editor: after [[w the picker shows {rows:?}");
        timer(100).await;
        frame();
        let _ = mac::save_window_png(ns_window, &path.with_file_name("editor-picker.png"));
        key(36, "\r");
        let (text, _) = state(cx);
        log::info!("editor: Enter inserted, last line {:?}", text.lines().last().unwrap_or(""));
        // From the note's start (Cmd-Up), Shift-Right twice and Shift-Down
        // twice: a selection over three lines.
        mac::post_key_with(ns_window, 126, "\u{F700}", mac::CMD);
        for _ in 0..2 {
            mac::post_key_with(ns_window, 124, "\u{F703}", mac::SHIFT);
        }
        for _ in 0..2 {
            mac::post_key_with(ns_window, 125, "\u{F701}", mac::SHIFT);
        }
        frame();
        let (text, sel) = state(cx);
        log::info!("editor: shift-selection {}..{} = {:?}", sel.from(), sel.to(), &text[sel.from() as usize..sel.to() as usize]);
        timer(200).await;
        frame();
        let _ = mac::save_window_png(ns_window, path);
    }
}

/// Title and Properties checks (`NOTOLIBRA_PROPERTIES_TEST=1`, with
/// `NOTOLIBRA_EDITOR_TEST`, `NOTOLIBRA_VAULT` and `NOTOLIBRA_EDITOR_FILE` set
/// to a copy of a note in a scratch vault). Opens the note through the note
/// pane and saves a picture of it to `path`. With
/// `NOTOLIBRA_PROPERTIES_STEPS=1` it then edits through real key events, as
/// a person would: appends to a text property, picks a tag from the
/// suggestions, adds a property, types a list item, and renames the note
/// (checking that links to it are rewritten). Logs `properties:` lines with
/// the file's text after each step and saves pictures beside `path`.
pub async fn properties_test(
    notes: Entity<crate::note_pane::NotePane>,
    window: AnyWindowHandle,
    path: &std::path::Path,
    cx: &mut AsyncApp,
) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    timer(500).await;
    let Some(file) = std::env::var_os("NOTOLIBRA_EDITOR_FILE").map(PathBuf::from) else {
        log::error!("properties: set NOTOLIBRA_EDITOR_FILE");
        return;
    };
    let _ = window.update(cx, |_, window, cx| notes.update(cx, |pane, cx| pane.open_for_test(file.clone(), window, cx)));
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        let frame = || mac::draw_frame(ns_window);
        // `NOTOLIBRA_PROPERTIES_SIZE=<width>x<height>`: the window size, so
        // the note pane can match a reference picture's width.
        if let Some((w, h)) = std::env::var("NOTOLIBRA_PROPERTIES_SIZE")
            .ok()
            .and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))))
        {
            mac::set_content_size(ns_window, w, h);
        }
        frame();
        timer(300).await;
        frame();
        let properties = cx.update(|cx| notes.read(cx).properties());
        let editor = cx.update(|cx| notes.read(cx).editor());
        let origin = cx.update(|cx| editor.read(cx).text_origin_for_test());
        let title = cx.update(|cx| properties.read(cx).title_bounds_for_test());
        log::info!("properties: text origin {origin:?}, title {title:?}");
        for (key, bounds) in cx.update(|cx| properties.read(cx).field_bounds_for_test()) {
            log::info!("properties: field {key} at {bounds:?}");
        }
        let _ = mac::save_window_png(ns_window, path);
        if std::env::var_os("NOTOLIBRA_PROPERTIES_STEPS").is_none() {
            return;
        }
        let shot = |name: &str| {
            frame();
            frame();
            let _ = mac::save_window_png(ns_window, &path.with_file_name(name));
        };
        let key = |code: u16, chars: &str| {
            mac::post_key(ns_window, true, code, chars);
            mac::post_key(ns_window, false, code, chars);
            mac::draw_frame(ns_window);
        };
        let typed = |text: &str| {
            for ch in text.chars() {
                let (code, chars) = match ch {
                    '-' => (27, "-".to_owned()),
                    ',' => (43, ",".to_owned()),
                    c if c.is_ascii_uppercase() => key_for(c.to_ascii_lowercase()),
                    c => key_for(c),
                };
                let chars = if ch.is_ascii_uppercase() { ch.to_string() } else { chars };
                mac::post_key(ns_window, true, code, &chars);
                mac::post_key(ns_window, false, code, &chars);
                mac::draw_frame(ns_window);
            }
        };
        let focus = |cx: &mut AsyncApp, what: &str| {
            let found =
                window.update(cx, |_, window, cx| properties.update(cx, |p, cx| p.focus_for_test(what, window, cx))).unwrap_or(false);
            mac::draw_frame(ns_window);
            found
        };
        let current = file.clone();
        let read_note = |cx: &mut AsyncApp| {
            let open = cx.update(|cx| notes.read(cx).open_path()).unwrap_or_else(|| current.clone());
            std::fs::read_to_string(&open).unwrap_or_default()
        };
        // The header's last lines and the body's first, on one line.
        let header = |text: &str| {
            let close = text[3..].find("\n---").map_or(text.len(), |i| i + 3);
            let start = text[..close].rfind('\n').and_then(|i| text[..i].rfind('\n')).unwrap_or(0);
            format!("{:?}", &text[start..(close + 24).min(text.len())])
        };
        // 1. A text property: the caret goes to the end, then " ok" is typed.
        let found = focus(cx, "source:text");
        mac::post_key_with(ns_window, 124, "\u{F703}", mac::CMD);
        typed(" ok");
        timer(700).await;
        frame();
        let text = read_note(cx);
        log::info!("properties: typed into source (found {found}): {:?}", text.lines().find(|l| l.starts_with("source:")).unwrap_or(""));
        // 2. The tags: "co" opens suggestions; Down and Enter pick one.
        let found = focus(cx, "tags:taginput");
        typed("co");
        timer(250).await;
        for _ in 0..2 {
            let _ = window.update(cx, |_, window, _| window.refresh());
            frame();
            timer(50).await;
        }
        shot("properties-tag.png");
        let popup = cx.update(|cx| properties.read(cx).popup_for_test());
        log::info!("properties: tag suggestions (found {found}): {popup:?}");
        key(125, "\u{F701}");
        key(36, "\r");
        timer(700).await;
        log::info!("properties: after choosing a tag: {}", header(&read_note(cx)));
        // 3. A list item typed into `related`, then Enter.
        let found = focus(cx, "related:list");
        typed("Plain item");
        key(36, "\r");
        timer(700).await;
        log::info!("properties: after a related item (found {found}): {}", header(&read_note(cx)));
        // 4. Add property: "mood", Enter.
        focus(cx, "add");
        typed("mood");
        timer(250).await;
        for _ in 0..2 {
            let _ = window.update(cx, |_, window, _| window.refresh());
            frame();
            timer(50).await;
        }
        shot("properties-add.png");
        key(36, "\r");
        timer(700).await;
        log::info!("properties: after adding mood: {}", header(&read_note(cx)));
        // The date: a click opens the calendar; picking the 20th sets it.
        let bounds = cx.update(|cx| properties.read(cx).date_bounds_for_test());
        let (x, y) = (f64::from(f32::from(bounds.left())) + 30., f64::from(f32::from(bounds.top())) + 12.);
        mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
        mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
        timer(250).await;
        for _ in 0..2 {
            let _ = window.update(cx, |_, window, _| window.refresh());
            frame();
            timer(50).await;
        }
        shot("properties-date.png");
        // Escape closes nothing here; a second click closes the calendar.
        mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
        mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
        timer(100).await;
        // External edits: a frontmatter-only change leaves the editor's
        // text and caret alone; a body change applies to the body.
        let open = cx.update(|cx| notes.read(cx).open_path()).unwrap_or_else(|| file.clone());
        cx.update(|cx| editor.update(cx, |editor, cx| editor.place_caret_for_test(5, cx)));
        let before = cx.update(|cx| (editor.read(cx).text().to_owned(), editor.read(cx).selection()));
        let disk = std::fs::read_to_string(&open).unwrap_or_default();
        let _ = std::fs::write(&open, disk.replace("rating: 4", "rating: 5"));
        timer(1800).await;
        frame();
        let after = cx.update(|cx| (editor.read(cx).text().to_owned(), editor.read(cx).selection()));
        let shown = cx.update(|cx| properties.read(cx).value_for_test("rating"));
        log::info!(
            "properties: external rating change: body unchanged {}, caret {:?} -> {:?}, Properties shows {shown:?}",
            before.0 == after.0,
            before.1,
            after.1
        );
        let disk = std::fs::read_to_string(&open).unwrap_or_default();
        let _ = std::fs::write(&open, disk.replace("# Body heading", "# Body heading changed"));
        timer(1800).await;
        let body = cx.update(|cx| editor.read(cx).text().lines().next().unwrap_or("").to_owned());
        log::info!("properties: external body change: the editor's first line is {body:?}");
        // Markdown source shows the whole note; Live preview the body again.
        cx.update(|cx| notes.update(cx, |pane, cx| pane.set_view_for_test(crate::editor::ViewMode::Source, cx)));
        frame();
        let first = cx.update(|cx| editor.read(cx).text().lines().next().unwrap_or("").to_owned());
        log::info!("properties: in source mode the editor starts with {first:?}");
        for _ in 0..2 {
            let _ = window.update(cx, |_, window, _| window.refresh());
            frame();
            timer(50).await;
        }
        shot("properties-source.png");
        cx.update(|cx| notes.update(cx, |pane, cx| pane.set_view_for_test(crate::editor::ViewMode::Reading, cx)));
        frame();
        for _ in 0..2 {
            let _ = window.update(cx, |_, window, _| window.refresh());
            frame();
            timer(50).await;
        }
        shot("properties-reading.png");
        cx.update(|cx| notes.update(cx, |pane, cx| pane.set_view_for_test(crate::editor::ViewMode::Live, cx)));
        frame();
        let first = cx.update(|cx| editor.read(cx).text().lines().next().unwrap_or("").to_owned());
        log::info!("properties: back in live preview the editor starts with {first:?}");
        // 5. Escape reverts the title; then a rename with Enter.
        let bounds = cx.update(|cx| properties.read(cx).title_bounds_for_test());
        let (x, y) = (f64::from(f32::from(bounds.left())) + 20., f64::from(f32::from(bounds.top())) + 20.);
        mac::send_mouse(ns_window, mac::MouseKind::Down, x, y);
        mac::send_mouse(ns_window, mac::MouseKind::Up, x, y);
        frame();
        mac::post_key_with(ns_window, 0, "a", mac::CMD);
        typed("Scratch");
        let state = window.update(cx, |_, window, cx| properties.read(cx).title_for_test(window, cx)).ok();
        log::info!("properties: after a click and typing, the title field holds {state:?}");
        key(53, "\u{1b}");
        let state = window.update(cx, |_, window, cx| properties.read(cx).title_for_test(window, cx)).ok();
        log::info!("properties: after Escape the title field holds {state:?}");
        timer(200).await;
        log::info!("properties: after Escape the open note is {:?}", cx.update(|cx| notes.read(cx).open_path()));
        focus(cx, "title");
        mac::post_key_with(ns_window, 0, "a", mac::CMD);
        typed("Interview notes");
        let state = window.update(cx, |_, window, cx| properties.read(cx).title_for_test(window, cx)).ok();
        log::info!("properties: the title field holds {state:?}");
        key(36, "\r");
        let state = window.update(cx, |_, window, cx| properties.read(cx).title_for_test(window, cx)).ok();
        log::info!("properties: after Enter the title field holds {state:?}");
        timer(400).await;
        frame();
        let open = cx.update(|cx| notes.read(cx).open_path());
        let errors = cx.update(|cx| properties.read(cx).errors_for_test());
        log::info!("properties: renamed to {open:?} (errors {errors:?})");
        if let Some(vault) = std::env::var_os("NOTOLIBRA_VAULT").map(PathBuf::from) {
            for entry in walk(&vault) {
                let text = std::fs::read_to_string(&entry).unwrap_or_default();
                if text.contains("Interview") {
                    log::info!(
                        "properties: {} mentions it: {:?}",
                        entry.display(),
                        text.lines().filter(|l| l.contains("Interview")).collect::<Vec<_>>()
                    );
                }
            }
        }
        // 6. An invalid name keeps the typed title and shows the error.
        focus(cx, "title");
        mac::post_key_with(ns_window, 0, "a", mac::CMD);
        typed("bad");
        mac::post_key(ns_window, true, 44, "/");
        mac::post_key(ns_window, false, 44, "/");
        typed("name");
        key(36, "\r");
        timer(200).await;
        let errors = cx.update(|cx| properties.read(cx).errors_for_test());
        log::info!("properties: an invalid name gives {errors:?}");
        timer(250).await;
        for _ in 0..2 {
            let _ = window.update(cx, |_, window, _| window.refresh());
            frame();
            timer(50).await;
        }
        shot("properties-error.png");
        let errors = cx.update(|cx| properties.read(cx).errors_for_test());
        log::info!("properties: after the picture the errors are {errors:?}");
        let _ = mac::save_window_png(ns_window, &path.with_file_name("properties-after.png"));
    }
}

/// Every file below `dir`.
fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Typing latency on the Electron editor's workload (archive/electron/scripts/test-input-latency.mjs):
/// a 15,605-word note, " typing should always feel immediate" typed 12
/// times at 35 ms per key (with a pause every third round, so autosave runs
/// both idle and under sustained typing), then 12 Left arrows. Each sample
/// is the time from sending the key event to the end of drawing the next
/// frame. Opens `NOTOLIBRA_EDITOR_FILE` through the note pane, so autosave
/// writes it; checks the saved file afterwards.
pub async fn editor_latency(notes: Entity<crate::note_pane::NotePane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let Some(file) = std::env::var_os("NOTOLIBRA_EDITOR_FILE").map(PathBuf::from) else {
        log::error!("latency: set NOTOLIBRA_EDITOR_FILE");
        return;
    };
    let original = std::fs::read_to_string(&file).unwrap_or_default();
    let editor = cx.update(|cx| notes.read(cx).editor());
    let ns_window = window
        .update(cx, |_, window, cx| {
            notes.update(cx, |notes, cx| notes.open_for_test(file.clone(), window, cx));
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        mac::draw_frame(ns_window);
        timer(300).await;
        // Click into "Type here." and go to its end, as the Electron test does.
        let typed = " typing should always feel immediate";
        let target = original.find("Type here.").map(|i| i + "Type here.".len()).unwrap_or(0) as u32;
        cx.update(|cx| editor.update(cx, |editor, cx| editor.place_caret_for_test(target, cx)));
        mac::draw_frame(ns_window);
        timer(500).await;
        let mut samples: Vec<f64> = Vec::new();
        let rounds = 12;
        for round in 0..rounds {
            for ch in typed.chars() {
                let (code, text) = key_for(ch);
                let start = std::time::Instant::now();
                mac::post_key(ns_window, true, code, &text);
                mac::post_key(ns_window, false, code, &text);
                mac::draw_frame(ns_window);
                samples.push(start.elapsed().as_secs_f64() * 1000.);
                if *samples.last().unwrap_or(&0.) > 25. {
                    log::info!("latency: slow keystroke {} ({:.1} ms)", samples.len(), samples.last().unwrap_or(&0.));
                }
                timer(35).await;
            }
            if round % 3 == 2 {
                timer(650).await;
            }
        }
        for _ in 0..12 {
            let start = std::time::Instant::now();
            mac::post_key(ns_window, true, 123, "\u{F702}");
            mac::post_key(ns_window, false, 123, "\u{F702}");
            mac::draw_frame(ns_window);
            samples.push(start.elapsed().as_secs_f64() * 1000.);
            timer(35).await;
        }
        // Scrolling: the whole note top to bottom in 30px steps (trackpad
        // sized), timing each frame.
        let mut scroll_samples: Vec<f64> = Vec::new();
        cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(0.), cx)));
        mac::draw_frame(ns_window);
        let height = cx.update(|cx| f32::from(editor.read(cx).content_height()));
        let mut y = 0.;
        while y < height {
            y += 30.;
            let start = std::time::Instant::now();
            cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(y), cx)));
            mac::draw_frame(ns_window);
            scroll_samples.push(start.elapsed().as_secs_f64() * 1000.);
        }
        scroll_samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let spct = |q: f64| scroll_samples[((scroll_samples.len() - 1) as f64 * q) as usize];
        log::info!(
            "latency: scrolling {:.0}px in {} frames: p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms",
            height,
            scroll_samples.len(),
            spct(0.5),
            spct(0.95),
            spct(1.0)
        );
        timer(2500).await;
        let mut sorted = samples.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let pct = |q: f64| sorted[((sorted.len() - 1) as f64 * q) as usize];
        log::info!(
            "latency: {} words, {} keystrokes: p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms",
            original.split_whitespace().count(),
            sorted.len(),
            pct(0.5),
            pct(0.95),
            pct(1.0)
        );
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        log::info!(
            "latency: saved file has the typed text {} times and is otherwise {}",
            saved.matches(typed).count(),
            if saved.replace(typed, "") == original { "unchanged" } else { "CHANGED" }
        );
        // External edits: with nothing unsaved, the note reloads quietly.
        let disk = std::fs::read_to_string(&file).unwrap_or_default();
        let _ = std::fs::write(&file, format!("{disk}\nAn external line.\n"));
        let written = std::time::Instant::now();
        let mut reloaded = false;
        while !reloaded && written.elapsed() < Duration::from_secs(8) {
            timer(50).await;
            reloaded = cx.update(|cx| editor.read(cx).text().contains("An external line."));
        }
        log::info!(
            "latency: external edit with nothing unsaved reloaded: {reloaded}, after {:.0} ms",
            written.elapsed().as_secs_f64() * 1000.
        );
        timer(500).await;
        // With unsaved edits, an external edit merges with them in the
        // note's text CRDT (`crate::text_files`): neither side is lost, and
        // the merged note saves.
        key_for('q');
        mac::post_key(ns_window, true, 12, "q");
        mac::post_key(ns_window, false, 12, "q");
        mac::draw_frame(ns_window);
        let disk = std::fs::read_to_string(&file).unwrap_or_default();
        let _ = std::fs::write(&file, format!("Added outside the app.\n{disk}"));
        timer(3000).await;
        let disk = std::fs::read_to_string(&file).unwrap_or_default();
        let kept = cx.update(|cx| editor.read(cx).text().contains('q') && editor.read(cx).text().contains("Added outside the app."));
        log::info!(
            "latency: external edit during unsaved edits merged: editor has both {kept}, saved file has both {}",
            disk.contains("Added outside the app.") && disk.contains('q')
        );
        let _ = mac::save_window_png(ns_window, path);
    }
}

/// `NOTOLIBRA_EDITOR_FUZZ=<steps>` with `NOTOLIBRA_EDITOR_TEST`: random
/// edits that change Markdown's structure (lists, quotes, fences, tables,
/// headings, math, embeds, reminders), selections, typed keys, undo and
/// redo, folds, bullet focus, view modes and outside edits, a frame after
/// each. With `NOTOLIBRA_EDITOR_VERIFY=1` every partial refresh is checked
/// against a full one (`editor::view::incremental`); the counts are logged.
/// `NOTOLIBRA_EDITOR_FUZZ_SEED` varies the run.
#[cfg(target_os = "macos")]
async fn editor_fuzz(
    editor: Entity<crate::editor::NoteEditor>,
    ns_window: *mut objc2::runtime::AnyObject,
    steps: usize,
    cx: &mut AsyncApp,
) {
    use crate::editor::ViewMode;
    use editor_core::input::EditorCommand;
    const PIECES: &[&str] = &[
        "\n",
        "\n\n",
        "- ",
        "* ",
        "1. ",
        "> ",
        "> [!info] Title\n> body",
        "# ",
        "## ",
        "```",
        "```js\n",
        "~~~",
        "$$",
        "$$\n",
        "$x$",
        "|",
        "| a | b |\n| - | - |\n| c | d |",
        "---",
        "===",
        "    ",
        "  ",
        "\t",
        "[",
        "]",
        "[[Note]]",
        "![[pic.png|200]]",
        "![[#^id]]",
        "[a]: /url\n",
        "[a]",
        "<div>",
        "</div>",
        "`",
        "**",
        "_",
        "==",
        "~~",
        "\\",
        "[ ] ",
        "- [x] ",
        "#tag ",
        " ^id",
        "word",
        "text here",
        "@reminder 2026-10-21 09:00 call",
        "é",
        "日本",
        "http://a.b ",
    ];
    let mut seed: u64 = std::env::var("NOTOLIBRA_EDITOR_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    let mut next = |n: usize| -> usize {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        if n == 0 { 0 } else { (seed % n as u64) as usize }
    };
    let boundary = |text: &str, mut at: usize| {
        at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let started = crate::editor::refresh_counts();
    let mut kinds = [0usize; 10];
    for step in 0..steps {
        let text = cx.update(|cx| editor.read(cx).text().to_owned());
        let len = text.len();
        // `NOTOLIBRA_EDITOR_FUZZ_MIX=edits`: only edits, selections, keys,
        // undo and outside edits (no folds, focus or modes, which decorate
        // every line), to exercise partial refreshes.
        let edits_only = std::env::var("NOTOLIBRA_EDITOR_FUZZ_MIX").as_deref() == Ok("edits");
        let roll = next(100);
        let roll = if edits_only && (75..=87).contains(&roll) { roll - 30 } else { roll };
        let kind = match roll {
            0..=41 => 0,
            42..=55 => 1,
            56..=65 => 2,
            66..=71 => 3,
            72..=74 => 4,
            75..=80 => 5,
            81..=84 => 6,
            85..=87 => 7,
            _ => 8,
        };
        kinds[kind] += 1;
        match kind {
            // Replace a stretch with Markdown pieces.
            0 => {
                let from = boundary(&text, next(len + 1));
                let to = boundary(&text, from + [0, 0, 1, 3, 12, 60][next(6)]).max(from);
                let insert: String = (0..next(4)).map(|_| PIECES[next(PIECES.len())]).collect();
                log::trace!("fuzz: replace {from}..{to} with {insert:?}");
                cx.update(|cx| editor.update(cx, |editor, cx| editor.replace_range(from, to, &insert, cx)));
            }
            // Select: a caret, or a range.
            1 => {
                let a = boundary(&text, next(len + 1)) as u32;
                let b = if next(3) == 0 { boundary(&text, next(len + 1)) as u32 } else { a };
                cx.update(|cx| editor.update(cx, |editor, cx| editor.select_for_test(a.min(b), a.max(b), cx)));
            }
            // Keys: a letter, space, Enter, Backspace, Tab, arrows.
            2 => {
                let (code, chars) = [
                    (7u16, "x"),
                    (49, " "),
                    (36, "\r"),
                    (51, "\u{7f}"),
                    (48, "\t"),
                    (123, "\u{F702}"),
                    (124, "\u{F703}"),
                    (125, "\u{F701}"),
                    (126, "\u{F700}"),
                ][next(9)];
                log::trace!("fuzz: key {code}");
                mac::post_key(ns_window, true, code, chars);
                mac::post_key(ns_window, false, code, chars);
            }
            3 => cx.update(|cx| editor.update(cx, |editor, cx| editor.exec_for_test(EditorCommand::Undo, cx))),
            4 => cx.update(|cx| editor.update(cx, |editor, cx| editor.exec_for_test(EditorCommand::Redo, cx))),
            // Fold or unfold somewhere.
            5 => cx.update(|cx| {
                editor.update(cx, |editor, cx| {
                    let anchors = editor.fold_anchors_for_test();
                    if !anchors.is_empty() {
                        let anchor = anchors[next(anchors.len())];
                        editor.toggle_fold_for_test(anchor, cx);
                    }
                })
            }),
            // Bullet focus on, elsewhere, or off.
            6 => {
                let at = (next(3) > 0).then(|| boundary(&text, next(len + 1)));
                cx.update(|cx| editor.update(cx, |editor, cx| editor.focus_at_for_test(at, cx)));
            }
            // Another view mode for a while.
            7 => {
                let mode = [ViewMode::Live, ViewMode::Live, ViewMode::Source, ViewMode::Reading][next(4)];
                log::trace!("fuzz: mode {mode:?}");
                cx.update(|cx| editor.update(cx, |editor, cx| editor.set_mode(mode, cx)));
            }
            // An outside edit (the file changed on disk).
            _ => {
                let from = boundary(&text, next(len + 1));
                let to = boundary(&text, from + next(20)).max(from);
                let changed = format!("{}{}{}", &text[..from], PIECES[next(PIECES.len())], &text[to..]);
                log::trace!("fuzz: outside edit {from}..{to}");
                cx.update(|cx| editor.update(cx, |editor, cx| editor.apply_external(&changed, cx)));
            }
        }
        mac::draw_frame(ns_window);
        log::trace!("fuzz: step {step}, kind {kind}");
        if step % 50 == 49 {
            // Let loads and timers run.
            cx.background_executor().timer(Duration::from_millis(5)).await;
            mac::draw_frame(ns_window);
        }
    }
    let ended = crate::editor::refresh_counts();
    log::info!(
        "fuzz: {steps} steps {kinds:?}; refreshes {} partial, {} full; verified {}, mismatched {}",
        ended.0 - started.0,
        ended.1 - started.1,
        ended.2 - started.2,
        ended.3 - started.3
    );
}

/// macOS virtual key code and characters for a typed character.
fn key_for(ch: char) -> (u16, String) {
    let code = match ch {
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
        ' ' => 49,
        _ => 0,
    };
    (code, ch.to_string())
}

/// Navigates through several pages the way the address bar does and logs the
/// width of each page's own scrollbar, which `SCROLL_SCRIPT` hides: every
/// gutter should be 0.
async fn navigation_test(browser: Entity<BrowserPane>, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let pages = [
        "https://en.wikipedia.org/wiki/Commonplace_book",
        "https://en.wikipedia.org/wiki/Index_card",
        "https://developer.mozilla.org/en-US/docs/Web/CSS/scrollbar-width",
        "https://en.wikipedia.org/wiki/Hypertext",
        "https://www.rust-lang.org/",
        "https://en.wikipedia.org/wiki/Personal_knowledge_management",
    ];
    let mut shown = 0;
    for url in pages {
        cx.update(|cx| browser.read(cx).navigate(url));
        timer(300).await;
        for _ in 0..150 {
            if cx.update(|cx| !browser.read(cx).page_state().lock().unwrap().loading) {
                break;
            }
            timer(100).await;
        }
        cx.update(|cx| browser.read(cx).run_script("document.title = 'gutter:' + (innerWidth - document.documentElement.clientWidth)"));
        timer(500).await;
        let title = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().title.clone());
        if title != "gutter:0" {
            shown += 1;
        }
        log::info!("navigation: {url}: {title}");
    }
    log::info!("navigation: page scrollbar shown on {shown} of {} pages", pages.len());
}

/// Plays a popular YouTube video with blocking off, then on, and logs what
/// the player received: ad slots in its response, and whether an ad is
/// showing 4 s and 12 s after load. Ads aren't served on every visit, so the
/// "off" run shows whether this visit would have had one.
async fn youtube_test(browser: Entity<BrowserPane>, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let url = std::env::var("NOTOLIBRA_YOUTUBE_URL").unwrap_or_else(|_| "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into());
    for _ in 0..1200 {
        if crate::ad_block::scriptlets_ready() {
            break;
        }
        timer(100).await;
    }
    const REPORT: &str = "(() => { const p = document.getElementById('movie_player'); \
        const r = p && p.getPlayerResponse ? p.getPlayerResponse() : null; \
        document.title = 'yt adPlacements:' + (r ? (r.adPlacements || []).length : 'none') + \
        ' playerAds:' + (r ? (r.playerAds || []).length : 'none') + \
        ' adShowing:' + !!(p && p.classList.contains('ad-showing')) + \
        ' time:' + (p && p.getCurrentTime ? p.getCurrentTime().toFixed(1) : '-') + \
        ' status:' + (r && r.playabilityStatus ? r.playabilityStatus.status : '-') + \
        ' wall:' + !!document.querySelector('yt-playability-error-supported-renderers:not([hidden])'); })()";
    for blocking in [false, true] {
        crate::ad_block::set_enabled_for(&url, blocking);
        cx.update(|cx| browser.read(cx).navigate(&url));
        for wait in [4000, 8000] {
            timer(wait).await;
            cx.update(|cx| browser.read(cx).run_script(REPORT));
            timer(300).await;
            let (title, blocked) = cx.update(|cx| {
                let state = browser.read(cx).page_state();
                let state = state.lock().unwrap();
                (state.title.clone(), state.blocked)
            });
            log::info!("youtube, blocking {blocking}: {title} ({blocked} requests blocked)");
        }
        // Background windows can't autoplay with sound: start it muted and
        // check the video advances.
        cx.update(|cx| {
            browser.read(cx).run_script("(() => { const p = document.getElementById('movie_player'); p.mute(); p.playVideo(); })()")
        });
        timer(5000).await;
        cx.update(|cx| browser.read(cx).run_script(REPORT));
        timer(300).await;
        let title = cx.update(|cx| browser.read(cx).page_state().lock().unwrap().title.clone());
        log::info!("youtube, blocking {blocking}, after play: {title}");
    }
    crate::ad_block::set_enabled_for(&url, true);
}

/// A rule for the test page's site that sets a global before the page's own
/// scripts run, proving scriptlets are injected at document start.
pub const ADBLOCK_TEST_FILTERS: &str = "ads-test.localhost##+js(set, notolibraTestScriptlet, true)";

/// A page with an ad script, a tracking pixel, ad boxes (one added after
/// load) and ordinary content. After 2.5 s it writes what got through into
/// its title.
pub const ADBLOCK_TEST_PAGE: &str = r#"<!doctype html>
<title>loading</title>
<script>window.scriptlet = window.notolibraTestScriptlet === true ? 'before-page' : 'missing';</script>
<script>window.adScript = 'blocked';</script>
<script src="https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js" onload="window.adScript='loaded'"></script>
<img src="https://www.google-analytics.com/collect?v=1&t=pageview" onload="window.pixel='loaded'" onerror="window.pixel='blocked'">
<div class="ad--300x250">ad box</div>
<div class="adsbygoogle-wrapper">ad wrapper</div>
<div id="late"></div>
<p class="content">Ordinary content</p>
<script>
setTimeout(() => { document.getElementById('late').innerHTML = '<div class="ad--728x90">late ad</div>'; }, 500);
setTimeout(() => {
  const shown = (sel) => getComputedStyle(document.querySelector(sel)).display !== 'none' ? 'shown' : 'hidden';
  document.title = ['scriptlet:' + window.scriptlet, 'script:' + window.adScript, 'pixel:' + (window.pixel || 'pending'),
    'box:' + shown('.ad--300x250'), 'wrapper:' + shown('.adsbygoogle-wrapper'),
    'late:' + shown('.ad--728x90'), 'content:' + shown('.content')].join(' ');
}, 2500);
</script>"#;

/// Serves `ADBLOCK_TEST_PAGE` from a local server and loads it once the
/// ad-block engine is ready, then logs the blocked-request count and what the
/// page reports (`main` adds `ADBLOCK_TEST_FILTERS` for this check). Expected:
/// `scriptlet:before-page script:loaded
/// pixel:blocked box:hidden wrapper:hidden late:hidden content:shown`. The ad
/// script "loads" because uBlock Origin's rules swap it for a silent
/// stand-in (`RUST_LOG=notolibra_native::engine_notolibra=trace` shows the redirect);
/// `script:blocked` means uBlock Origin's resources weren't available. The page is loaded from
/// `ads-test.localhost` because EasyList turns generic hiding off on
/// `localhost` and `127.0.0.1`.
async fn ad_block_test(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else {
        log::error!("cannot start the test page server");
        return;
    };
    let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for mut stream in listener.incoming().flatten() {
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ADBLOCK_TEST_PAGE}",
                ADBLOCK_TEST_PAGE.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    for _ in 0..1200 {
        if crate::ad_block::scriptlets_ready() {
            break;
        }
        timer(100).await;
    }
    cx.update(|cx| browser.read(cx).navigate(&format!("http://ads-test.localhost:{port}/")));
    timer(4000).await;
    let (blocked, title) = cx.update(|cx| {
        let state = browser.read(cx).page_state();
        let state = state.lock().unwrap();
        (state.blocked, state.title.clone())
    });
    log::info!("ad block: {blocked} requests blocked; page reports {title}");
    let page_url = format!("http://ads-test.localhost:{port}/");
    // Switched off for the site, everything loads and shows.
    crate::ad_block::set_enabled_for(&page_url, false);
    cx.update(|cx| browser.read(cx).navigate(&page_url));
    timer(4000).await;
    let (blocked_off, title_off) = cx.update(|cx| {
        let state = browser.read(cx).page_state();
        let state = state.lock().unwrap();
        (state.blocked, state.title.clone())
    });
    log::info!("ad block off for the site: {blocked_off} requests blocked; page reports {title_off}");
    crate::ad_block::set_enabled_for(&page_url, true);
    // Drawn outside the window's update: inside one, App is borrowed and
    // gpui skips the frame.
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = mac::ns_window_of(window, cx) {
        mac::draw_frame(ns_window);
        let _ = mac::save_window_png(ns_window, path);
    }
}

/// Scrolls the page with trackpad-like wheel events (every 8 ms or
/// `NOTOLIBRA_WHEEL_INTERVAL`, a few
/// pixels each, 250 of them or `NOTOLIBRA_WHEEL_STEPS`) and logs how evenly frames arrived, how long
/// showing each took, and how long each event's dispatch held the main thread.
async fn wheel_test(browser: Entity<BrowserPane>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    use crate::osr::perf;
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let Some((x, y)) = cx.update(|cx| browser.read(cx).page_origin()) else {
        log::error!("no page");
        return;
    };
    let at = point(px(x + 200.), px(y + 200.));
    let delta: f32 = std::env::var("NOTOLIBRA_WHEEL_DELTA").ok().and_then(|d| d.parse().ok()).unwrap_or(4.5);
    log::info!("wheel before: {:?}", cx.update(|cx| browser.read(cx).scroll_metrics()));
    perf::FRAMES.lock().unwrap().clear();
    perf::ENABLED.store(true, Ordering::Relaxed);
    let started = Instant::now();
    let mut dispatch = Vec::new();
    let interval: u64 = std::env::var("NOTOLIBRA_WHEEL_INTERVAL").ok().and_then(|n| n.parse().ok()).unwrap_or(8);
    let steps: usize = std::env::var("NOTOLIBRA_WHEEL_STEPS").ok().and_then(|n| n.parse().ok()).unwrap_or(250);
    for step in 0..steps {
        let phase = match step {
            0 => TouchPhase::Started,
            _ if step + 1 == steps => TouchPhase::Ended,
            _ => TouchPhase::Moved,
        };
        let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-delta))),
            modifiers: Modifiers::default(),
            touch_phase: phase,
        });
        let sent = Instant::now();
        let _ = window.update(cx, |_, window, cx| {
            window.dispatch_event(event, cx);
        });
        dispatch.push(sent.elapsed());
        timer(interval).await;
    }
    timer(300).await;
    perf::ENABLED.store(false, Ordering::Relaxed);
    let elapsed = started.elapsed();
    log::info!("wheel after: {:?}", cx.update(|cx| browser.read(cx).scroll_metrics()));
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    let summary = |name: &str, mut values: Vec<f64>| {
        if values.is_empty() {
            log::info!("{name}: none");
            return;
        }
        values.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
        log::info!(
            "{name}: n {} p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
            values.len(),
            at(0.5),
            at(0.95),
            at(0.99),
            values[values.len() - 1]
        );
    };
    let frames = perf::FRAMES.lock().unwrap().clone();
    let gaps = |samples: &[(Instant, Duration)]| -> Vec<f64> { samples.windows(2).map(|pair| ms(pair[1].0 - pair[0].0)).collect() };
    log::info!("wheel run {:.0} ms, {} frames ({:.1} fps)", ms(elapsed), frames.len(), frames.len() as f64 / elapsed.as_secs_f64());
    summary("frame interval", gaps(&frames));
    summary("frame show", frames.iter().map(|(_, d)| ms(*d)).collect());
    summary("wheel dispatch", dispatch.iter().map(|d| ms(*d)).collect());
    let long: Vec<String> =
        gaps(&frames).iter().enumerate().filter(|(_, gap)| **gap > 20.).map(|(index, gap)| format!("#{index} {gap:.1}")).collect();
    log::info!("frame gaps over 20 ms: {}", long.join(", "));
}

/// Pinches over the page as a trackpad does (through the window's dispatch,
/// as AppKit's magnify events arrive) and checks it zooms as in Chrome: the
/// page hears ctrl+wheel first, then its visual viewport zooms in, and back.
async fn pinch_test(browser: Entity<BrowserPane>, window: AnyWindowHandle, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let Some((x, y)) = cx.update(|cx| browser.read(cx).page_origin()) else {
        log::error!("pinch: FAIL no page");
        return;
    };
    let at = point(px(x + 200.), px(y + 200.));
    let read = async |cx: &mut AsyncApp| {
        let task = cx.update(|cx| {
            browser.read(cx).evaluate("JSON.stringify([visualViewport.scale, Number(document.title) || 0])", Duration::from_secs(3), cx)
        });
        task.await.unwrap_or_else(|error| format!("error {error}"))
    };
    cx.update(|cx| browser.read(cx).run_script("document.title = '0'; addEventListener('wheel', e => { if (e.ctrlKey) document.title = String(Number(document.title) + 1) }, { passive: true })"));
    timer(300).await;
    let before = read(cx).await;
    // Real AppKit magnify events through the window, or gpui's dispatch.
    let native = std::env::var_os("NOTOLIBRA_PINCH_NATIVE").is_some();
    let pinch = async |deltas: &[f32], cx: &mut AsyncApp| {
        let mut phases = vec![TouchPhase::Started];
        phases.extend(deltas.iter().map(|_| TouchPhase::Moved));
        phases.push(TouchPhase::Ended);
        for (index, phase) in phases.into_iter().enumerate() {
            let delta = if phase == TouchPhase::Moved { deltas[index - 1] } else { 0. };
            if native {
                let appkit_phase = match phase {
                    TouchPhase::Started => 1,
                    TouchPhase::Moved => 2,
                    TouchPhase::Ended | TouchPhase::Cancelled => 4,
                };
                let kind = mac::ns_window_of(window, cx).map(|ns| {
                    mac::send_magnify(ns, f64::from(f32::from(at.x)), f64::from(f32::from(at.y)), f64::from(delta), appkit_phase)
                });
                if index == 0 {
                    log::info!("pinch: AppKit made event type {kind:?}");
                }
            } else {
                let event = PlatformInput::Pinch(PinchEvent { position: at, delta, modifiers: Modifiers::default(), phase });
                let _ = window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
            }
            timer(16).await;
        }
        timer(500).await;
    };
    pinch(&[0.1; 12], cx).await;
    let zoomed = read(cx).await;
    pinch(&[-0.1; 30], cx).await;
    let back = read(cx).await;
    let scale = |s: &str| s.trim_matches('"').trim_start_matches('[').split(',').next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.);
    let wheels = |s: &str| s.trim_matches('"').trim_end_matches(']').rsplit(',').next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let pass = |ok: bool| if ok { "PASS" } else { "FAIL" };
    log::info!("pinch: before {before}, pinched open {zoomed}, pinched closed {back}");
    log::info!("pinch: {} the page hears ctrl+wheel", pass(wheels(&zoomed) > 0));
    log::info!("pinch: {} pinching open zooms the page in", pass(scale(&zoomed) > 1.5));
    log::info!("pinch: {} pinching closed zooms it back out", pass((scale(&back) - 1.).abs() < 0.01));
}

async fn scroll_test(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    log::info!("scroll before: {:?}", cx.update(|cx| browser.read(cx).scroll_metrics()));
    cx.update(|cx| browser.read(cx).run_script("window.scrollTo(0, 2000)"));
    timer(800).await;
    log::info!("scroll after script: {:?}", cx.update(|cx| browser.read(cx).scroll_metrics()));
    let Some((x, y)) = cx.update(|cx| browser.read(cx).thumb_center()) else {
        log::error!("no scrollbar thumb");
        return;
    };
    log::info!("thumb centre at ({x}, {y})");
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    #[cfg(target_os = "macos")]
    if let Some(ns_window) = ns_window {
        let ns_window = ns_window as *mut _;
        mac::send_mouse(ns_window, mac::MouseKind::Down, x as f64, y as f64);
        // The pointer drifts 200 px left over the page as it moves down, so
        // the drag has to keep following it outside the strip.
        for step in 1..=10 {
            timer(16).await;
            mac::send_mouse(ns_window, mac::MouseKind::Dragged, x as f64 - step as f64 * 20., y as f64 + step as f64 * 15.);
            mac::draw_frame(ns_window);
        }
        timer(100).await;
        log::info!("scroll mid-drag, pointer over the page: {:?}", cx.update(|cx| browser.read(cx).scroll_metrics()));
        mac::send_mouse(ns_window, mac::MouseKind::Up, x as f64 - 200., y as f64 + 150.);
        timer(100).await;
        // After release, moving the pointer must not scroll any more.
        mac::send_mouse(ns_window, mac::MouseKind::Moved, x as f64 - 200., y as f64 + 400.);
    }
    timer(800).await;
    log::info!("scroll after thumb drag: {:?}", cx.update(|cx| browser.read(cx).scroll_metrics()));
    let _ = window.update(cx, |_, window, _| {
        #[cfg(target_os = "macos")]
        if let Some(ns_window) = mac::ns_window(window) {
            let _ = mac::save_window_png(ns_window, path);
        }
    });
}

/// Drags the divider left of the browser 300 px to the right, across the page,
/// with synthetic mouse events sent through the window, then saves a picture.
async fn drag_divider(browser: Entity<BrowserPane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let Some(start_x) = cx.update(|cx| browser.read(cx).divider_x()) else {
        log::error!("the page has no layout yet");
        return;
    };
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    let y = 600.;
    log::info!("dragging the divider from x={start_x}");
    #[cfg(target_os = "macos")]
    let watch = screen_guard::watch();
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        mac::send_mouse(ns_window, mac::MouseKind::Down, start_x as f64, y);
        for step in 1..=30 {
            cx.background_executor().timer(Duration::from_millis(16)).await;
            mac::send_mouse(ns_window, mac::MouseKind::Dragged, start_x as f64 + step as f64 * 10., y);
            mac::draw_frame(ns_window);
            if step == 3 {
                let dragging = cx.update(|cx| cx.has_active_drag());
                let divider = cx.update(|cx| browser.read(cx).divider_x());
                log::info!("after 3 drag events: GPUI drag active {dragging}, divider {divider:?}");
            }
            if step % 10 == 5 || std::env::var_os("NOTOLIBRA_DRAG_FRAMES").is_some() {
                // Mid-drag: one frame after the divider moved.
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let file = path.with_file_name(format!("{}-drag{step}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
                let _ = mac::save_window_png(ns_window, &file);
            }
        }
        cx.background_executor().timer(Duration::from_millis(16)).await;
        mac::send_mouse(ns_window, mac::MouseKind::Up, start_x as f64 + 300., y);
        mac::draw_frame(ns_window);
        let divider = cx.update(|cx| browser.read(cx).divider_x());
        log::info!("after dragging 300 px right: divider {divider:?}");
    }
    // Then drag it back left (the page grows), saving a frame right after a move.
    cx.background_executor().timer(Duration::from_millis(800)).await;
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        let from = start_x as f64 + 300.;
        mac::send_mouse(ns_window, mac::MouseKind::Down, from, y);
        for step in 1..=30 {
            cx.background_executor().timer(Duration::from_millis(8)).await;
            mac::send_mouse(ns_window, mac::MouseKind::Dragged, from - step as f64 * 8., y);
            mac::draw_frame(ns_window);
            if step % 10 == 0 || std::env::var_os("NOTOLIBRA_DRAG_FRAMES").is_some() {
                cx.background_executor().timer(Duration::from_millis(4)).await;
                let file = path.with_file_name(format!("{}-grow{step}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
                let _ = mac::save_window_png(ns_window, &file);
            }
        }
        mac::send_mouse(ns_window, mac::MouseKind::Up, from - 240., y);
        mac::draw_frame(ns_window);
    }
    cx.background_executor().timer(Duration::from_millis(1500)).await;
    let end_x = cx.update(|cx| browser.read(cx).divider_x());
    // Expected: 300 px right, then 240 px back, ending 60 px right of the start.
    log::info!("divider moved from x={start_x} to x={end_x:?} (expected {})", start_x + 60.);
    #[cfg(target_os = "macos")]
    match watch.finish(Duration::from_millis(300), cx).await {
        Ok(()) => log::info!("drag: PASS nothing on screen while the divider drags"),
        Err(shown) => log::error!("drag: FAIL nothing on screen while the divider drags: {shown}"),
    }
    let file = path.with_file_name(format!("{}-dragged.png", path.file_stem().unwrap_or_default().to_string_lossy()));
    #[cfg(target_os = "macos")]
    match mac::save_window_png(ns_window as *mut _, &file) {
        Ok(()) => log::info!("saved {}", file.display()),
        Err(error) => log::error!("cannot save {}: {error:#}", file.display()),
    }
}

/// Shrinks the window a little every frame, like a live drag, saving pictures
/// mid-drag (`<stem>-frame<N>.png`) and once settled.
async fn animated_resize(window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    let save = |name: String| {
        let file = path.with_file_name(format!("{}-{name}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        #[cfg(target_os = "macos")]
        match mac::save_window_png(ns_window as *mut _, &file) {
            Ok(()) => log::info!("saved {}", file.display()),
            Err(error) => log::error!("cannot save {}: {error:#}", file.display()),
        }
    };
    // Shrink, then grow, in both width and height, saving every frame.
    for step in 0..60 {
        let t = if step < 30 { step } else { 60 - step } as f64;
        // Width only, like resizing the window from its side.
        let (width, height) = (1400. - t * 16., 860.);
        #[cfg(target_os = "macos")]
        mac::set_content_size(ns_window as *mut _, width, height);
        cx.background_executor().timer(Duration::from_millis(16)).await;
        save(format!("frame{step}"));
    }
    cx.background_executor().timer(Duration::from_millis(1500)).await;
    save("settled".into());
}

/// Shrinks and regrows the window, saving a picture at each size:
/// `<path stem>-<width>x<height>.png`.
async fn resize_sequence(window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let sizes = [(1400., 860.), (1000., 860.), (760., 700.), (560., 600.), (1200., 800.)];
    for (width, height) in sizes {
        // Resize outside GPUI's window update: AppKit calls back into GPUI synchronously.
        let ns_window = window
            .update(cx, |_, window, _| {
                #[cfg(target_os = "macos")]
                return mac::ns_window(window).map(|ptr| ptr as usize);
                #[cfg(not(target_os = "macos"))]
                None::<usize>
            })
            .ok()
            .flatten();
        #[cfg(target_os = "macos")]
        if let Some(ns_window) = ns_window {
            mac::set_content_size(ns_window as *mut _, width, height);
        }
        cx.background_executor().timer(Duration::from_millis(1200)).await;
        let file = path.with_file_name(format!("{}-{width}x{height}.png", path.file_stem().unwrap_or_default().to_string_lossy()));
        let _ = window.update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            if let Some(ns_window) = mac::ns_window(window) {
                match mac::save_window_png(ns_window, &file) {
                    Ok(()) => log::info!("saved {}", file.display()),
                    Err(error) => log::error!("cannot save {}: {error:#}", file.display()),
                }
            }
        });
    }
}

/// Themes and typography (`NOTOLIBRA_THEME_TEST=all` or a comma-separated
/// list of theme ids, with `NOTOLIBRA_EDITOR_TEST`, `NOTOLIBRA_VAULT` a
/// scratch vault under the temporary directory and `NOTOLIBRA_EDITOR_FILE` a
/// note in it). Opens the note through the note pane, then for each theme
/// saves it as the Settings dialog does (writing the scratch vault's
/// `.second-brain/settings.md`), checks the editor is the same instance with
/// the same text and selection, and saves `<path stem>-<theme>.png`. Then it
/// edits the settings file by hand (a larger serif font, taller lines, no
/// readable width, no guides), waits for the pane's watch to apply it, logs
/// the editor's typography and saves `<path stem>-typography.png`.
/// `NOTOLIBRA_EDITOR_MODE=reading|source` picks the view,
/// `NOTOLIBRA_THEME_SIZE=<w>x<h>` the window size, and
/// `NOTOLIBRA_THEME_SELECT=<text>` selects that text after the last theme
/// (`<path stem>-selection.png`).
pub async fn theme_test(notes: Entity<crate::note_pane::NotePane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    use note_model::palette::ThemeId;
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    timer(500).await;
    let vault =
        std::env::var_os("NOTOLIBRA_VAULT").map(PathBuf::from).filter(|v| v.starts_with(std::env::temp_dir()) || v.starts_with("/tmp"));
    let (Some(vault), Some(file)) = (vault, std::env::var_os("NOTOLIBRA_EDITOR_FILE").map(PathBuf::from)) else {
        log::error!(
            "theme: set NOTOLIBRA_VAULT to a scratch vault under the temporary directory and NOTOLIBRA_EDITOR_FILE to a note in it"
        );
        return;
    };
    let themes: Vec<ThemeId> = match std::env::var("NOTOLIBRA_THEME_TEST").as_deref() {
        Ok("all") | Ok("1") | Err(_) => ThemeId::ALL.to_vec(),
        Ok(list) => list.split(',').filter_map(ThemeId::from_id).collect(),
    };
    let original = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = window.update(cx, |_, window, cx| notes.update(cx, |pane, cx| pane.open_for_test(file.clone(), window, cx)));
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        let frame = || mac::draw_frame(ns_window);
        if let Some((w, h)) = std::env::var("NOTOLIBRA_THEME_SIZE")
            .ok()
            .and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))))
        {
            mac::set_content_size(ns_window, w, h);
        }
        let editor = cx.update(|cx| notes.read(cx).editor());
        let mode = match std::env::var("NOTOLIBRA_EDITOR_MODE").as_deref() {
            Ok("reading") => crate::editor::ViewMode::Reading,
            Ok("source") => crate::editor::ViewMode::Source,
            _ => crate::editor::ViewMode::Live,
        };
        // Through the pane, as its view menu does (Reading view's Properties are read-only).
        cx.update(|cx| notes.update(cx, |pane, cx| pane.set_view_for_test(mode, cx)));
        mac::send_mouse(ns_window, mac::MouseKind::Moved, 5., 5.);
        // Mentions and embeds load in the background.
        for _ in 0..20 {
            frame();
            timer(50).await;
        }
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let before = cx.update(|cx| (editor.entity_id(), editor.read(cx).text().to_owned(), editor.read(cx).selection()));
        let settings_file = vault.join(".second-brain").join("settings.md");
        for theme in themes {
            // Timed inside the update, which excludes its effect flush.
            // The Settings dialog's save path.
            let (result, saved_in) = cx.update(|cx| {
                let started = std::time::Instant::now();
                (crate::appearance::choose_theme(theme, cx), started.elapsed())
            });
            let started = std::time::Instant::now();
            frame();
            let drawn_in = started.elapsed();
            for _ in 0..4 {
                frame();
                timer(50).await;
            }
            let (same, surface) = cx.update(|cx| {
                let current = notes.read(cx).editor();
                let editor = current.read(cx);
                ((current.entity_id(), editor.text().to_owned(), editor.selection()) == before, editor.typography_for_test().5)
            });
            let saved = std::fs::read_to_string(&settings_file).unwrap_or_default();
            let line = saved.lines().find(|line| line.starts_with("theme:")).unwrap_or("(none)").to_owned();
            log::info!(
                "theme: {} saved and applied in {:.1} ms, the next frame drawn in {:.1} ms: {result:?}; settings.md {line:?}; same editor, text and selection: {same}; note surface {:?}",
                theme.id(),
                saved_in.as_secs_f64() * 1000.,
                drawn_in.as_secs_f64() * 1000.,
                gpui_kit::Rgba::from(surface),
            );
            let _ = mac::save_window_png(ns_window, &path.with_file_name(format!("{stem}-{}.png", theme.id())));
        }
        // `NOTOLIBRA_THEME_SELECT=<text>`: select the first occurrence of
        // the text, focused, for `<path stem>-selection.png`.
        if let Ok(needle) = std::env::var("NOTOLIBRA_THEME_SELECT") {
            let found = cx.update(|cx| editor.read(cx).text().find(&needle));
            if let Some(at) = found {
                let _ = window.update(cx, |_, window, cx| {
                    let handle = editor.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                });
                cx.update(|cx| editor.update(cx, |editor, cx| editor.select_for_test(at as u32, (at + needle.len()) as u32, cx)));
                for _ in 0..4 {
                    frame();
                    timer(50).await;
                }
                let _ = mac::save_window_png(ns_window, &path.with_file_name(format!("{stem}-selection.png")));
            }
            log::info!("theme: selected {needle:?}: {}", found.is_some());
        }
        // Typography, edited by hand: the watch applies it within 1.5 s.
        let old = std::fs::read_to_string(&settings_file).unwrap_or_default();
        let edited = old.replacen(
            "---\n",
            "---\nfontSize: 20\nlineHeight: 1.8\nfontFamily: serif\nreadableWidth: false\nindentationGuides: false\n",
            1,
        );
        let _ = std::fs::write(&settings_file, &edited);
        let started = std::time::Instant::now();
        let mut applied = false;
        for _ in 0..80 {
            frame();
            timer(50).await;
            if cx.update(|cx| crate::appearance::settings(cx).font_size == 20.) {
                applied = true;
                break;
            }
        }
        for _ in 0..4 {
            frame();
            timer(50).await;
        }
        let (font, line, measure, family, width, _) = cx.update(|cx| editor.read(cx).typography_for_test());
        // (The selection may be the one `NOTOLIBRA_THEME_SELECT` made.)
        let same = cx.update(|cx| (editor.entity_id(), editor.read(cx).text().to_owned()) == (before.0, before.1.clone()));
        log::info!(
            "theme: hand-edited typography applied: {applied} after {:.0} ms; editor font {font:?} line {line:?} measure {measure:?} family {family}; laid out {width:?} wide; same editor and text: {same}",
            started.elapsed().as_secs_f64() * 1000.
        );
        let _ = mac::save_window_png(ns_window, &path.with_file_name(format!("{stem}-typography.png")));
        // An invalid value keeps the current appearance.
        let _ = std::fs::write(&settings_file, edited.replacen("fontSize: 20", "fontSize: 40", 1));
        for _ in 0..40 {
            frame();
            timer(50).await;
        }
        log::info!("theme: after fontSize: 40, the font size is still {}", cx.update(|cx| crate::appearance::settings(cx).font_size));
        let note = std::fs::read_to_string(&file).unwrap_or_default();
        log::info!("theme: the note is unchanged on disk: {}", note == original);
    }
}

/// The Settings dialog (`NOTOLIBRA_SETTINGS_TEST=1`, with
/// `NOTOLIBRA_EDITOR_TEST`, `NOTOLIBRA_VAULT` a scratch vault under the
/// temporary directory and `NOTOLIBRA_EDITOR_FILE` a note in it). Opens the
/// dialog with ⌘, as a real key event, pictures each category
/// (`<path stem>-<category>.png`), then: drags the Font size range with real
/// mouse events and steps it with the arrow keys, turns off Readable line
/// length (`-disabled.png`, Note width greyed), searches (`-search.png`,
/// `-empty.png`), makes the settings file unreadable and saves
/// (`-error.png`, the footer's refusal), and closes with Escape. Logs the
/// settings file after each save. `NOTOLIBRA_SETTINGS_SIZE=<w>x<h>` sets the
/// window size (1400x900 matches the Electron capture).
pub async fn settings_test(
    notes: Entity<crate::note_pane::NotePane>,
    browser: Option<Entity<crate::browser_pane::BrowserPane>>,
    window: AnyWindowHandle,
    path: &std::path::Path,
    cx: &mut AsyncApp,
) {
    use crate::settings_dialog::{Category, SettingsDialog, dialog_in};
    use note_model::settings::SettingValue;
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    timer(500).await;
    let vault =
        std::env::var_os("NOTOLIBRA_VAULT").map(PathBuf::from).filter(|v| v.starts_with(std::env::temp_dir()) || v.starts_with("/tmp"));
    let (Some(vault), Some(file)) = (vault, std::env::var_os("NOTOLIBRA_EDITOR_FILE").map(PathBuf::from)) else {
        log::error!(
            "settings: set NOTOLIBRA_VAULT to a scratch vault under the temporary directory and NOTOLIBRA_EDITOR_FILE to a note in it"
        );
        return;
    };
    let _ = window.update(cx, |_, window, cx| notes.update(cx, |pane, cx| pane.open_for_test(file.clone(), window, cx)));
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        let frame = || mac::draw_frame(ns_window);
        if let Some((w, h)) = std::env::var("NOTOLIBRA_SETTINGS_SIZE")
            .ok()
            .and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))))
        {
            mac::set_content_size(ns_window, w, h);
        }
        // Focus the editor, as a person typing would be, then ⌘,.
        let editor = cx.update(|cx| notes.read(cx).editor());
        let _ = window.update(cx, |_, window, cx| {
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        frame();
        mac::post_app_key(ns_window, 43, ",", mac::CMD);
        for _ in 0..4 {
            frame();
            timer(50).await;
        }
        let dialog = window.update(cx, |_, window, cx| dialog_in(window, cx)).ok().flatten();
        log::info!("settings: ⌘, opened the dialog: {}", dialog.is_some());
        let dialog: Entity<SettingsDialog> = match dialog {
            Some(dialog) => dialog,
            None => {
                let _ = window.update(cx, |_, window, cx| crate::settings_dialog::open_in(window, cx));
                let Some(dialog) = window.update(cx, |_, window, cx| dialog_in(window, cx)).ok().flatten() else { return };
                dialog
            }
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let shot = |name: &str| {
            let _ = mac::save_window_png(ns_window, &path.with_file_name(format!("{stem}-{name}.png")));
        };
        let settings_file = vault.join(".second-brain").join("settings.md");
        let file_keys = || {
            std::fs::read_to_string(&settings_file).unwrap_or_default().lines().filter(|l| l.contains(':')).collect::<Vec<_>>().join("; ")
        };
        mac::send_mouse(ns_window, mac::MouseKind::Moved, 2., 2.);
        for category in Category::ALL {
            let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_category(category, window, cx)));
            for _ in 0..3 {
                frame();
                timer(40).await;
            }
            let slug: String = category
                .label()
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphabetic() { c } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            shot(&slug);
        }
        // A click through gpui's dispatch: the pointer moves there and is
        // drawn hovering, then presses and releases.
        let click = |at: Point<Pixels>, cx: &mut AsyncApp| {
            let _ = window.update(cx, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: at,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
            });
            mac::draw_frame(ns_window);
        };
        let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_category(Category::Appearance, window, cx)));
        frame();
        timer(40).await;
        // Readable line length off with a click: Note width's range greys out.
        frame();
        match cx.update(|cx| dialog.read(cx).bounds_for_test("readableWidth")) {
            Some(toggle) => {
                log::info!("settings: the Readable line length toggle at {toggle:?}");
                click(toggle.center(), cx)
            }
            None => log::error!("settings: no Readable line length toggle drawn"),
        }
        log::info!("settings: after the toggle click readable width is {}", cx.update(|cx| crate::appearance::settings(cx).readable_width));
        // Drag Font size from its thumb to three quarters along, then step it.
        let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_category(Category::Appearance, window, cx)));
        frame();
        timer(40).await;
        frame();
        if let Some(track) = cx.update(|cx| dialog.read(cx).bounds_for_test("fontSize")) {
            let y = f64::from(f32::from(track.center().y));
            let x0 = f64::from(f32::from(track.left())) + 8. + (f64::from(f32::from(track.size.width)) - 16.) / 3.;
            let x1 = f64::from(f32::from(track.left())) + 8. + (f64::from(f32::from(track.size.width)) - 16.) * 0.75;
            // Through gpui's input dispatch (as the wheel test sends wheel
            // events): the range sits over the browser pane, where AppKit
            // would hand a synthetic window event to the page's native view.
            let send = |event: PlatformInput, cx: &mut AsyncApp| {
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(event, cx);
                });
            };
            let at = |x: f64| point(px(x as f32), px(y as f32));
            send(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at(x0),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            frame();
            log::info!("settings: track {track:?}; after the press the drag is {:?}", cx.update(|cx| dialog.read(cx).drag_for_test()));
            for step in 1..=6 {
                let x = x0 + (x1 - x0) * step as f64 / 6.;
                send(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: at(x),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                frame();
            }
            let during = (cx.update(|cx| crate::appearance::settings(cx).font_size), cx.update(|cx| dialog.read(cx).drag_for_test()));
            send(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at(x1),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                }),
                cx,
            );
            frame();
            let after = cx.update(|cx| crate::appearance::settings(cx).font_size);
            log::info!(
                "settings: dragged Font size: saved {} with the draft {:?} while dragging, {after} after release; file: {}",
                during.0,
                during.1,
                file_keys()
            );
            for _ in 0..2 {
                mac::post_key(ns_window, true, 124, "\u{F703}");
                mac::post_key(ns_window, false, 124, "\u{F703}");
                frame();
            }
            log::info!(
                "settings: two Right arrows: font size {}; footer {:?}",
                cx.update(|cx| crate::appearance::settings(cx).font_size),
                cx.update(|cx| dialog.read(cx).footer_for_test())
            );
        } else {
            log::error!("settings: no Font size track drawn");
        }
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.save("fontSize", SettingValue::Number(16.), cx)));
        mac::send_mouse(ns_window, mac::MouseKind::Moved, 2., 2.);
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        shot("disabled");
        log::info!(
            "settings: readable width off: measure {:?}; file: {}",
            cx.update(|cx| crate::appearance::settings(cx).measure()),
            file_keys()
        );
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.save("readableWidth", SettingValue::Bool(true), cx)));
        // The Color theme select: open it, picture the menu, choose with the keys.
        frame();
        if let Some(select) = cx.update(|cx| dialog.read(cx).bounds_for_test("theme")) {
            log::info!("settings: the Color theme select at {select:?}");
            click(select.center(), cx);
            for _ in 0..3 {
                frame();
                timer(40).await;
            }
            shot("select");
            for (code, text) in [(125u16, "\u{F701}"), (125, "\u{F701}"), (36, "\r")] {
                mac::post_key(ns_window, true, code, text);
                mac::post_key(ns_window, false, code, text);
                frame();
            }
            log::info!(
                "settings: Color theme chosen from its menu with ↓↓ Enter: {}; file: {}",
                cx.update(|cx| crate::appearance::settings(cx).theme.id()),
                file_keys()
            );
            for _ in 0..3 {
                frame();
                timer(40).await;
            }
            shot("chosen");
            let _ = cx.update(|cx| {
                dialog.update(cx, |d, cx| {
                    d.save(
                        "theme",
                        SettingValue::Id(
                            std::env::var("NOTOLIBRA_SETTINGS_THEME")
                                .ok()
                                .and_then(|t| note_model::palette::ThemeId::from_id(&t))
                                .unwrap_or_default()
                                .id(),
                        ),
                        cx,
                    )
                })
            });
        }
        // Search.
        let query = std::env::var("NOTOLIBRA_SETTINGS_SEARCH").unwrap_or_else(|_| "font".into());
        let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_query_for_test(&query, window, cx)));
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        shot("search");
        let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_query_for_test("zzzz", window, cx)));
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        shot("empty");
        let _ = window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_query_for_test("", window, cx)));
        // A file that no longer reads: the save is refused and the footer says why.
        let good = std::fs::read_to_string(&settings_file).unwrap_or_default();
        let _ = std::fs::write(&settings_file, "---\nfontSize: [\n---\n");
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.save("autoPair", SettingValue::Bool(false), cx)));
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        shot("error");
        log::info!(
            "settings: with unreadable settings the footer says {:?}; file unchanged: {}",
            cx.update(|cx| dialog.read(cx).footer_for_test()),
            std::fs::read_to_string(&settings_file).unwrap_or_default() == "---\nfontSize: [\n---\n"
        );
        let _ = std::fs::write(&settings_file, &good);
        // Editor settings reach the editor.
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.save("autoPair", SettingValue::Bool(false), cx)));
        frame();
        log::info!("settings: autoPair off reached the editor: {}", cx.update(|cx| !editor.read(cx).auto_pair_for_test()));
        let _ = cx.update(|cx| dialog.update(cx, |d, cx| d.save("autoPair", SettingValue::Bool(true), cx)));
        // Escape closes.
        let _ = window.update(cx, |_, window, cx| {
            let query = dialog.read(cx).focus_handle(cx);
            window.focus(&query, cx);
        });
        frame();
        mac::post_key(ns_window, true, 53, "\u{1b}");
        mac::post_key(ns_window, false, 53, "\u{1b}");
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        log::info!(
            "settings: Escape closed the dialog: {}",
            window.update(cx, |_, window, cx| dialog_in(window, cx).is_none()).unwrap_or(false)
        );
        log::info!("settings: final file: {}", file_keys());
        let opened = |cx: &mut AsyncApp| window.update(cx, |_, window, cx| dialog_in(window, cx).is_some()).unwrap_or(false);
        let close = |cx: &mut AsyncApp| {
            let _ = window.update(cx, |_, window, cx| crate::settings_dialog::close_for_test(window, cx));
        };
        // The ribbon's Settings button, 18px above the ribbon's foot.
        let height = window.update(cx, |_, window, _| window.viewport_size().height).unwrap_or(px(0.));
        click(point(px(22.), height - px(18.)), cx);
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        log::info!("settings: the ribbon's button opened the dialog: {}", opened(cx));
        close(cx);
        frame();
        // ⌘, while a web page has focus: its keys go to Chromium too.
        if let Some(browser) = browser {
            let _ = window.update(cx, |_, window, cx| {
                let handle = browser.read(cx).page_focus_for_test();
                window.focus(&handle, cx);
            });
            frame();
            mac::post_app_key(ns_window, 43, ",", mac::CMD);
            for _ in 0..4 {
                frame();
                timer(50).await;
            }
            log::info!("settings: ⌘, with the page focused opened the dialog: {}", opened(cx));
            close(cx);
        } else {
            log::info!("settings: no browser pane to focus");
        }
        // File → Open Vault… and Settings' Change… reach the workspace's
        // chooser, which logs instead of showing the panel in checks.
        log::info!("settings: dispatching Open Vault");
        let _ = window.update(cx, |_, window, cx| window.dispatch_action(Box::new(crate::appearance::OpenVault), cx));
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
    }
}

/// Linked and Unlinked mentions (`NOTOLIBRA_MENTIONS_TEST=1`, with
/// `NOTOLIBRA_EDITOR_TEST`, `NOTOLIBRA_VAULT` set to a scratch copy of
/// `native/fixtures/mentions` and `NOTOLIBRA_EDITOR_FILE` to
/// its `Welcome.md`). Opens the note, waits for the reference index, logs
/// the counts and saves a picture to `path`. Options:
/// - `NOTOLIBRA_MENTIONS_SIZE=<w>x<h>`: the window size;
/// - `NOTOLIBRA_MENTIONS_EXPAND=1`: expands Unlinked mentions first;
/// - `NOTOLIBRA_MENTIONS_SCROLL=<px>`: scrolls the note first;
/// - `NOTOLIBRA_MENTIONS_CLICK=<n>`: then clicks the nth row drawn (from 0)
///   and logs which note opened at which offset, with the line there, and
///   saves `<path>-click.png`.
pub async fn mentions_test(notes: Entity<crate::note_pane::NotePane>, window: AnyWindowHandle, path: &std::path::Path, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    timer(500).await;
    let Some(file) = std::env::var_os("NOTOLIBRA_EDITOR_FILE").map(PathBuf::from) else {
        log::error!("mentions: set NOTOLIBRA_EDITOR_FILE");
        return;
    };
    let _ = window.update(cx, |_, window, cx| notes.update(cx, |pane, cx| pane.open_for_test(file.clone(), window, cx)));
    let ns_window = window
        .update(cx, |_, window, _| {
            #[cfg(target_os = "macos")]
            return mac::ns_window(window).map(|ptr| ptr as usize);
            #[cfg(not(target_os = "macos"))]
            None::<usize>
        })
        .ok()
        .flatten();
    let Some(ns_window) = ns_window else { return };
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window as *mut _;
        let frame = || mac::draw_frame(ns_window);
        if let Some((w, h)) = std::env::var("NOTOLIBRA_MENTIONS_SIZE")
            .ok()
            .and_then(|size| size.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))))
        {
            mac::set_content_size(ns_window, w, h);
        }
        let view = cx.update(|cx| notes.read(cx).mentions_for_test());
        let editor = cx.update(|cx| notes.read(cx).editor());
        let started = std::time::Instant::now();
        for _ in 0..200 {
            frame();
            if cx.update(|cx| view.read(cx).counts_for_test().0.is_some()) {
                break;
            }
            timer(25).await;
        }
        let counts = cx.update(|cx| view.read(cx).counts_for_test());
        log::info!("mentions: counts {counts:?} after {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
        if std::env::var_os("NOTOLIBRA_MENTIONS_EXPAND").is_some() {
            let _ = cx.update(|cx| view.update(cx, |view, cx| view.set_unlinked_collapsed_for_test(false, cx)));
            // Lay the taller footer out before scrolling within it.
            for _ in 0..2 {
                frame();
                timer(50).await;
            }
        }
        if let Some(y) = std::env::var("NOTOLIBRA_MENTIONS_SCROLL").ok().and_then(|y| y.parse::<f32>().ok()) {
            let _ = cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(y), cx)));
        }
        // The pointer away from the rows, as the Electron capture puts it.
        mac::send_mouse(ns_window, mac::MouseKind::Moved, 5., 5.);
        for _ in 0..3 {
            frame();
            timer(50).await;
        }
        let _ = mac::save_window_png(ns_window, path);
        // Draw the view afresh, so the rows' bounds are this frame's (GPUI
        // Fast reuses a clean view's prepaint without running its canvases).
        let _ = cx.update(|cx| view.update(cx, |_, cx| cx.notify()));
        frame();
        timer(50).await;
        frame();
        let footer = cx.update(|cx| editor.read(cx).footer_origin_for_test());
        let rows: Vec<_> = cx
            .update(|cx| view.read(cx).rows_for_test())
            .into_iter()
            .map(|(source, offset, b)| (source, offset, Bounds::new(point(b.origin.x + footer.x, b.origin.y + footer.y), b.size)))
            .collect();
        for (source, offset, bounds) in &rows {
            log::info!("mentions: row {source} at {offset}: {bounds:?}");
        }
        // `NOTOLIBRA_MENTIONS_WHEEL=1`: wheel down with the pointer over the
        // footer (its first row drawn), which blocks the mouse except for
        // scrolling; the note should scroll.
        if std::env::var_os("NOTOLIBRA_MENTIONS_WHEEL").is_some() {
            let at = rows.first().map(|(_, _, bounds)| bounds.center()).unwrap_or(point(footer.x + px(40.), footer.y + px(20.)));
            mac::send_mouse(ns_window, mac::MouseKind::Moved, f64::from(at.x), f64::from(at.y));
            frame();
            let before = cx.update(|cx| editor.read(cx).scroll_y());
            for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended] {
                let event = PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                    modifiers: Modifiers::default(),
                    touch_phase: phase,
                });
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(event, cx);
                });
                frame();
                timer(30).await;
            }
            let after = cx.update(|cx| editor.read(cx).scroll_y());
            log::info!("mentions: wheel over the footer at {at:?}: scroll_y {before:?} -> {after:?} (scrolled: {})", after > before);
            // Back where it was, so a click check after this hits the rows logged above.
            let _ = cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(before, cx)));
            for _ in 0..2 {
                frame();
                timer(30).await;
            }
        }
        let Some(index) = std::env::var("NOTOLIBRA_MENTIONS_CLICK").ok().and_then(|n| n.parse::<usize>().ok()) else { return };
        let Some((source, offset, bounds)) = rows.get(index).cloned() else {
            log::error!("mentions: no row {index} on screen ({} drawn)", rows.len());
            return;
        };
        let mut center = bounds.center();
        // `NOTOLIBRA_MENTIONS_CLICK_AT=<x>,<y>`: click there instead (window points).
        if let Some((x, y)) = std::env::var("NOTOLIBRA_MENTIONS_CLICK_AT")
            .ok()
            .and_then(|at| at.split_once(',').and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))))
        {
            center = point(px(x), px(y));
        }
        mac::send_mouse(ns_window, mac::MouseKind::Moved, f64::from(center.x), f64::from(center.y));
        for _ in 0..3 {
            frame();
            timer(50).await;
        }
        let _ = mac::save_window_png(
            ns_window,
            &path.with_file_name(format!("{}-hover.png", path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())),
        );
        mac::send_mouse(ns_window, mac::MouseKind::Down, f64::from(center.x), f64::from(center.y));
        mac::send_mouse(ns_window, mac::MouseKind::Up, f64::from(center.x), f64::from(center.y));
        for _ in 0..6 {
            frame();
            timer(50).await;
        }
        let open = cx.update(|cx| notes.read(cx).open_path());
        let (head, line, scroll) = cx.update(|cx| {
            let editor = editor.read(cx);
            let head = editor.selection().head as usize;
            let text = editor.text();
            let start = text[..head].rfind('\n').map_or(0, |i| i + 1);
            let end = text[head..].find('\n').map_or(text.len(), |i| head + i);
            (head, text[start..end].to_owned(), editor.scroll_y())
        });
        log::info!(
            "mentions: clicked row {index} ({source} at {offset}); opened {open:?}, caret {head} on {line:?}, scrolled to {scroll:?}"
        );
        let _ = mac::save_window_png(
            ns_window,
            &path.with_file_name(format!("{}-click.png", path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())),
        );
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use gpui_kit::{AnyWindowHandle, AsyncApp, Window};
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_foundation::NSPoint;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{ffi::c_void, os::unix::ffi::OsStrExt, path::Path};

    pub fn ns_window(window: &Window) -> Option<*mut AnyObject> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let view = appkit.ns_view.as_ptr() as *mut AnyObject;
        // SAFETY: GPUI's view, alive while the window is.
        let ns_window: *mut AnyObject = unsafe { msg_send![view, window] };
        (!ns_window.is_null()).then_some(ns_window)
    }

    pub enum MouseKind {
        Down,
        Dragged,
        Up,
        Moved,
        RightDown,
        RightUp,
    }

    /// Draws one GPUI frame now. The test window is off-screen, so macOS
    /// reports it hidden and GPUI's display link doesn't run; input arrives
    /// but nothing redraws until something asks. This asks the way AppKit does
    /// for a layer that needs display.
    /// The window's `NSWindow`, for drawing and pictures outside its update.
    pub fn ns_window_of(window: AnyWindowHandle, cx: &mut AsyncApp) -> Option<*mut AnyObject> {
        let ns = window.update(cx, |_, window, _| ns_window(window).map(|p| p as usize)).ok().flatten();
        ns.map(|p| p as *mut AnyObject)
    }

    /// Asks gpui's view for a frame the way AppKit does. Call it outside
    /// any gpui update: inside one, App is borrowed and the frame is skipped
    /// (gpui logs "RefCell already borrowed").
    pub fn draw_frame(ns_window: *mut AnyObject) {
        // SAFETY: AppKit calls on the main thread with a live window.
        unsafe {
            let mut views: Vec<*mut AnyObject> = vec![msg_send![ns_window, contentView]];
            while let Some(view) = views.pop() {
                if view.is_null() {
                    continue;
                }
                let draws: bool = msg_send![view, respondsToSelector: objc2::sel!(displayLayer:)];
                let layer: *mut AnyObject = msg_send![view, layer];
                if draws && !layer.is_null() {
                    let _: () = msg_send![view, displayLayer: layer];
                    return;
                }
                let subviews: *mut AnyObject = msg_send![view, subviews];
                let count: usize = msg_send![subviews, count];
                for index in 0..count {
                    views.push(msg_send![subviews, objectAtIndex: index]);
                }
            }
        }
    }

    /// Sends a synthetic left-button event through the window's normal event
    /// path. `x`, `y` are window-content coordinates, origin top-left.
    pub fn send_mouse(ns_window: *mut AnyObject, kind: MouseKind, x: f64, y: f64) {
        send_mouse_with(ns_window, kind, x, y, 0);
    }

    /// `send_mouse` with modifier flags (`CMD`, `SHIFT`).
    pub fn send_mouse_with(ns_window: *mut AnyObject, kind: MouseKind, x: f64, y: f64, flags: usize) {
        send_mouse_clicks(ns_window, kind, x, y, flags, 1);
    }

    /// `send_mouse_with` with AppKit's click count (2 for a double click).
    pub fn send_mouse_clicks(ns_window: *mut AnyObject, kind: MouseKind, x: f64, y: f64, flags: usize, clicks: isize) {
        let event_type: usize = match kind {
            MouseKind::Down => 1,
            MouseKind::Up => 2,
            MouseKind::RightDown => 3,
            MouseKind::RightUp => 4,
            MouseKind::Dragged => 6,
            MouseKind::Moved => 5,
        };
        if event_type == 6 {
            super::screen_guard::arm();
        }
        // SAFETY: AppKit calls on the main thread with a live window.
        unsafe {
            let content: *mut AnyObject = msg_send![ns_window, contentView];
            let bounds: objc2_foundation::NSRect = msg_send![content, bounds];
            let location = NSPoint::new(x, bounds.size.height - y);
            let number: isize = msg_send![ns_window, windowNumber];
            let event: *mut AnyObject = msg_send![
                objc2::class!(NSEvent),
                mouseEventWithType: event_type,
                location: location,
                modifierFlags: flags,
                timestamp: 0f64,
                windowNumber: number,
                context: std::ptr::null::<AnyObject>(),
                eventNumber: 0isize,
                clickCount: clicks,
                pressure: 1f32
            ];
            if !event.is_null() {
                let _: () = msg_send![ns_window, sendEvent: event];
            }
        }
    }

    /// Posts a synthetic left-button event to the application's event queue.
    pub fn post_mouse(ns_window: *mut AnyObject, kind: MouseKind, x: f64, y: f64) {
        let event_type: usize = match kind {
            MouseKind::Down => 1,
            MouseKind::Up => 2,
            MouseKind::Dragged => 6,
            MouseKind::Moved => 5,
            MouseKind::RightDown => 3,
            MouseKind::RightUp => 4,
        };
        if event_type == 6 {
            super::screen_guard::arm();
        }
        // SAFETY: AppKit calls on the main thread with a live window.
        unsafe {
            let content: *mut AnyObject = msg_send![ns_window, contentView];
            let bounds: objc2_foundation::NSRect = msg_send![content, bounds];
            let location = NSPoint::new(x, bounds.size.height - y);
            let number: isize = msg_send![ns_window, windowNumber];
            let event: *mut AnyObject = msg_send![
                objc2::class!(NSEvent),
                mouseEventWithType: event_type,
                location: location,
                modifierFlags: 0usize,
                timestamp: 0f64,
                windowNumber: number,
                context: std::ptr::null::<AnyObject>(),
                eventNumber: 0isize,
                clickCount: 1isize,
                pressure: 1f32
            ];
            post(event);
        }
    }

    /// Sends a synthetic key event straight to the window (a background test
    /// window is never the key window, so the application wouldn't route it).
    /// NSEventModifierFlagCommand.
    pub const CMD: usize = 1 << 20;
    /// NSEventModifierFlagShift.
    pub const SHIFT: usize = 1 << 17;
    /// NSEventModifierFlagOption.
    pub const ALT: usize = 1 << 19;
    /// NSEventModifierFlagControl.
    pub const CTRL: usize = 1 << 18;

    /// A modifier key pressed or released alone (NSEventTypeFlagsChanged):
    /// `modifiers` are the flags now held, `key_code` the key (58 is left ⌥).
    pub fn post_flags(ns_window: *mut AnyObject, key_code: u16, modifiers: usize) {
        // SAFETY: AppKit calls on the main thread with a live window.
        unsafe {
            let number: isize = msg_send![ns_window, windowNumber];
            let text = objc2_foundation::NSString::from_str("");
            let event: *mut AnyObject = msg_send![
                objc2::class!(NSEvent),
                keyEventWithType: 12usize,
                location: NSPoint::new(0., 0.),
                modifierFlags: modifiers,
                timestamp: 0f64,
                windowNumber: number,
                context: std::ptr::null::<AnyObject>(),
                characters: &*text,
                charactersIgnoringModifiers: &*text,
                isARepeat: false,
                keyCode: key_code
            ];
            if !event.is_null() {
                let _: () = msg_send![ns_window, sendEvent: event];
            }
        }
    }

    /// A trackpad magnify (pinch) event at window-content point (`x`, `y`,
    /// origin top-left), sent through the window as AppKit delivers one.
    /// `phase` is the gesture phase: 1 began, 2 changed, 4 ended. Returns the event's
    /// type as AppKit made it (30 is magnify).
    pub fn send_magnify(ns_window: *mut AnyObject, x: f64, y: f64, magnification: f64, phase: u32) -> usize {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreate(source: *const c_void) -> *mut c_void;
            fn CGEventSetType(event: *mut c_void, kind: u32);
            fn CGEventSetLocation(event: *mut c_void, point: NSPoint);
            fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
            fn CGEventSetDoubleValueField(event: *mut c_void, field: u32, value: f64);
            fn CFRelease(object: *mut c_void);
        }
        // SAFETY: AppKit and Core Graphics on the main thread, a live window.
        unsafe {
            let content: *mut AnyObject = msg_send![ns_window, contentView];
            let bounds: objc2_foundation::NSRect = msg_send![content, bounds];
            let in_window = NSPoint::new(x, bounds.size.height - y);
            let on_screen: NSPoint = msg_send![ns_window, convertPointToScreen: in_window];
            let screens: *mut AnyObject = msg_send![objc2::class!(NSScreen), screens];
            let main: *mut AnyObject = msg_send![screens, objectAtIndex: 0usize];
            let frame: objc2_foundation::NSRect = msg_send![main, frame];
            let event = CGEventCreate(std::ptr::null());
            // kCGSEventGesture with a zoom HID type: AppKit's magnify.
            CGEventSetType(event, 29);
            // AppKit gives a window-less event's screen point as its
            // location in the window, so the point is the window's.
            let _ = on_screen;
            CGEventSetLocation(event, NSPoint::new(in_window.x, frame.size.height - in_window.y));
            CGEventSetIntegerValueField(event, 110, 8);
            CGEventSetDoubleValueField(event, 113, magnification);
            CGEventSetIntegerValueField(event, 132, i64::from(phase));
            let number: isize = msg_send![ns_window, windowNumber];
            CGEventSetIntegerValueField(event, 91, number as i64);
            CGEventSetIntegerValueField(event, 92, number as i64);
            let ns_event: *mut AnyObject = msg_send![objc2::class!(NSEvent), eventWithCGEvent: event];
            CFRelease(event);
            if ns_event.is_null() {
                return 0;
            }
            let kind: usize = msg_send![ns_event, type];
            let _: () = msg_send![ns_window, sendEvent: ns_event];
            kind
        }
    }

    /// A key press and release with modifier flags (for example `CMD`).
    pub fn post_key_with(ns_window: *mut AnyObject, key_code: u16, characters: &str, modifiers: usize) {
        for down in [true, false] {
            // SAFETY: AppKit calls on the main thread with a live window.
            unsafe {
                let number: isize = msg_send![ns_window, windowNumber];
                let text = objc2_foundation::NSString::from_str(characters);
                let event: *mut AnyObject = msg_send![
                    objc2::class!(NSEvent),
                    keyEventWithType: if down { 10usize } else { 11usize },
                    location: NSPoint::new(0., 0.),
                    modifierFlags: modifiers,
                    timestamp: 0f64,
                    windowNumber: number,
                    context: std::ptr::null::<AnyObject>(),
                    characters: &*text,
                    charactersIgnoringModifiers: &*text,
                    isARepeat: false,
                    keyCode: key_code
                ];
                if !event.is_null() {
                    let _: () = msg_send![ns_window, sendEvent: event];
                }
            }
        }
    }

    /// A key press sent through the application (`NSApp sendEvent:`), which
    /// offers it to the main menu's key equivalents first, as a real key
    /// press is; sending to the window instead re-enters gpui from inside its
    /// own key handling when a menu item matches.
    pub fn post_app_key(ns_window: *mut AnyObject, key_code: u16, characters: &str, modifiers: usize) {
        for down in [true, false] {
            // SAFETY: AppKit calls on the main thread with a live window.
            unsafe {
                let number: isize = msg_send![ns_window, windowNumber];
                let text = objc2_foundation::NSString::from_str(characters);
                let event: *mut AnyObject = msg_send![
                    objc2::class!(NSEvent),
                    keyEventWithType: if down { 10usize } else { 11usize },
                    location: NSPoint::new(0., 0.),
                    modifierFlags: modifiers,
                    timestamp: 0f64,
                    windowNumber: number,
                    context: std::ptr::null::<AnyObject>(),
                    characters: &*text,
                    charactersIgnoringModifiers: &*text,
                    isARepeat: false,
                    keyCode: key_code
                ];
                let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
                if !event.is_null() && !app.is_null() {
                    let _: () = msg_send![app, sendEvent: event];
                }
            }
        }
    }

    pub fn post_key(ns_window: *mut AnyObject, down: bool, key_code: u16, characters: &str) {
        // SAFETY: AppKit calls on the main thread with a live window.
        unsafe {
            let number: isize = msg_send![ns_window, windowNumber];
            let text = objc2_foundation::NSString::from_str(characters);
            let event: *mut AnyObject = msg_send![
                objc2::class!(NSEvent),
                keyEventWithType: if down { 10usize } else { 11usize },
                location: NSPoint::new(0., 0.),
                modifierFlags: 0usize,
                timestamp: 0f64,
                windowNumber: number,
                context: std::ptr::null::<AnyObject>(),
                characters: &*text,
                charactersIgnoringModifiers: &*text,
                isARepeat: false,
                keyCode: key_code
            ];
            if !event.is_null() {
                let _: () = msg_send![ns_window, sendEvent: event];
            }
        }
    }

    unsafe fn post(event: *mut AnyObject) {
        if event.is_null() {
            return;
        }
        unsafe {
            let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, postEvent: event, atStart: false];
        }
    }

    pub fn set_content_size(ns_window: *mut AnyObject, width: f64, height: f64) {
        // SAFETY: a live NSWindow, on the main thread.
        unsafe {
            let _: () = msg_send![ns_window, setContentSize: objc2_foundation::NSSize::new(width, height)];
        }
    }

    pub fn move_offscreen(ns_window: *mut AnyObject) {
        // SAFETY: a live NSWindow, on the main thread.
        unsafe {
            unconstrain_frames(ns_window);
            let _: () = msg_send![ns_window, setFrameOrigin: NSPoint::new(-30000., -30000.)];
            let _: () = msg_send![ns_window, orderBack: std::ptr::null::<AnyObject>()];
        }
    }

    /// AppKit keeps a titled window's top edge on a screen
    /// (`-[NSWindow constrainFrameRect:toScreen:]`, applied when the window
    /// is ordered in and when its frame changes), so until October 19, 2026
    /// the "off-screen" test window sat at -1360,1085 with its top-left
    /// 40×32 pt in the screen's bottom-left corner, behind other windows but
    /// visible wherever none covered it (`capture::screen_guard` found it).
    /// The window's class returns frames as given, in hidden runs only:
    /// this runs from `move_offscreen`, and the class is this process's.
    unsafe fn unconstrain_frames(ns_window: *mut AnyObject) {
        use objc2_foundation::NSRect;
        extern "C-unwind" fn as_given(_: *mut AnyObject, _: objc2::runtime::Sel, frame: NSRect, _: *mut AnyObject) -> NSRect {
            frame
        }
        // SAFETY: the method's signature matches its type encoding; the
        // class is the live window's.
        unsafe {
            let class = objc2::ffi::object_getClass(ns_window) as *mut objc2::runtime::AnyClass;
            let imp: objc2::runtime::Imp = std::mem::transmute(as_given as extern "C-unwind" fn(_, _, _, _) -> _);
            objc2::ffi::class_replaceMethod(
                class,
                objc2::sel!(constrainFrameRect:toScreen:),
                imp,
                c"{CGRect={CGPoint=dd}{CGSize=dd}}@:{CGRect={CGPoint=dd}{CGSize=dd}}@".as_ptr(),
            );
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCreateImage(rect: CGRect, options: u32, window: u32, image: u32) -> *mut c_void;
    }
    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageDestinationCreateWithURL(url: *const c_void, kind: *const c_void, count: usize, options: *const c_void) -> *mut c_void;
        fn CGImageDestinationAddImage(dest: *mut c_void, image: *const c_void, properties: *const c_void);
        fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(alloc: *const c_void, bytes: *const u8, len: isize, is_dir: bool) -> *const c_void;
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const i8, encoding: u32) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    const INCLUDING_WINDOW: u32 = 1 << 3;
    const BOUNDS_IGNORE_FRAMING: u32 = 1 << 0;
    const UTF8: u32 = 0x0800_0100;

    /// Saves the window's own pixels (from the window server, not the screen) as a PNG.
    pub fn save_window_png(ns_window: *mut AnyObject, path: &Path) -> anyhow::Result<()> {
        // SAFETY: CoreGraphics/ImageIO calls with owned objects released below.
        unsafe {
            let number: isize = msg_send![ns_window, windowNumber];
            let null_rect = CGRect { x: f64::INFINITY, y: f64::INFINITY, w: 0., h: 0. };
            let image = CGWindowListCreateImage(null_rect, INCLUDING_WINDOW, number as u32, BOUNDS_IGNORE_FRAMING);
            anyhow::ensure!(!image.is_null(), "the window server returned no image");
            let bytes = path.as_os_str().as_bytes();
            let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, false);
            let kind = CFStringCreateWithCString(std::ptr::null(), c"public.png".as_ptr(), UTF8);
            let dest = CGImageDestinationCreateWithURL(url, kind, 1, std::ptr::null());
            anyhow::ensure!(!dest.is_null(), "cannot create {}", path.display());
            CGImageDestinationAddImage(dest, image, std::ptr::null());
            let ok = CGImageDestinationFinalize(dest);
            CFRelease(dest);
            CFRelease(kind);
            CFRelease(url);
            CFRelease(image);
            anyhow::ensure!(ok, "cannot write {}", path.display());
        }
        Ok(())
    }
}

/// The math gallery's geometry, shared with
/// `archive/electron/scripts/native-editor/gen-math-layout-goldens.mjs --sheet`: formulas
/// stacked down a 780px-wide sheet, 16px text (math at 1.1em), 24px apart.
pub const MATH_SHEET_WIDTH: f32 = 780.;
const MATH_SHEET_LEFT: f32 = 40.;
const MATH_SHEET_GAP: f32 = 24.;
const MATH_TEXT_SIZE: f32 = 16.;
const MATH_DISPLAY_WIDTH: f32 = 700.;

/// Paints every formula in the file `NOTOLIBRA_MATH_TEST` names (one per
/// line; `D:` marks display math) in an off-screen window, and saves a
/// picture to `path`. For comparison with KaTeX in Chromium; see
/// docs/native-editor.md.
pub async fn math_test(workspace: AnyWindowHandle, path: PathBuf, cx: &mut AsyncApp) {
    let Some(file) = std::env::var_os("NOTOLIBRA_MATH_TEST") else { return };
    let formulas: Vec<(String, bool)> = std::fs::read_to_string(&file)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| match l.strip_prefix("D:") {
            Some(rest) => (rest.replace('⏎', "\n"), true),
            None => (l.replace('⏎', "\n"), false),
        })
        .collect();
    // Measure the sheet in the workspace window, so the sheet's window fits it.
    let height = workspace.update(cx, |_, window, _| math_sheet_height(&formulas, window)).unwrap_or(1200.);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(MATH_SHEET_WIDTH), px(height.ceil()))))),
        focus: false,
        titlebar: None,
        ..Default::default()
    };
    let window =
        cx.update(|cx| gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| MathSheet { formulas: formulas.clone(), log: true })));
    let Ok((window, _sheet)) = window else {
        log::error!("math: cannot open the sheet window");
        return;
    };
    let _ = window.update(cx, |_, window, _| move_offscreen(window));
    cx.background_executor().timer(Duration::from_millis(300)).await;
    #[cfg(target_os = "macos")]
    {
        let ns = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten();
        if let Some(ns) = ns {
            mac::draw_frame(ns as *mut _);
            mac::draw_frame(ns as *mut _);
            match mac::save_window_png(ns as *mut _, &path) {
                Ok(()) => log::info!("math: saved {} formulas to {}", formulas.len(), path.display()),
                Err(error) => log::error!("math: {error:#}"),
            }
        }
    }
}

fn math_sheet_height(formulas: &[(String, bool)], window: &mut Window) -> f32 {
    let mut cache = crate::editor::math::MathCache::new();
    let text = px(MATH_TEXT_SIZE);
    let mut y = MATH_SHEET_GAP;
    for (source, display) in formulas {
        let l = cache.layout_in(source, *display, text, gpui::white(), Some(px(MATH_DISPLAY_WIDTH)), window);
        y += f32::from(l.ascent + l.descent) + MATH_SHEET_GAP;
    }
    y
}

struct MathSheet {
    formulas: Vec<(String, bool)>,
    log: bool,
}

impl Render for MathSheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let formulas = self.formulas.clone();
        let log = std::mem::take(&mut self.log);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let theme = crate::editor::theme::Theme::default();
                window.paint_quad(fill(bounds, theme.surface));
                let mut cache = crate::editor::math::MathCache::new();
                let text = px(MATH_TEXT_SIZE);
                let mut y = bounds.top() + px(MATH_SHEET_GAP);
                for (source, display) in &formulas {
                    let l = cache.layout_in(source, *display, text, theme.text, Some(px(MATH_DISPLAY_WIDTH)), window);
                    // Display formulas are centred in the 700px block.
                    let x = if *display && !l.error {
                        bounds.left() + px(MATH_SHEET_LEFT) + ((px(MATH_DISPLAY_WIDTH) - l.width) / 2.).max(px(0.))
                    } else {
                        bounds.left() + px(MATH_SHEET_LEFT)
                    };
                    crate::editor::math::paint(&l, point(x, y + l.ascent), window);
                    if log {
                        log::info!(
                            "math: {:?} display={display} width {:.2} height {:.2} depth {:.2} line +{:.2} -{:.2} error {}",
                            source,
                            f32::from(l.width),
                            f32::from(l.height),
                            f32::from(l.depth),
                            f32::from(l.ascent),
                            f32::from(l.descent),
                            l.error
                        );
                    }
                    // Block offsets are LayoutUnits (1/64 device px) in Chromium.
                    let snapped = ((f32::from(y + l.ascent + l.descent + px(MATH_SHEET_GAP)) * 128.).round()) / 128.;
                    y = px(snapped);
                }
            },
        )
        .size_full()
    }
}
