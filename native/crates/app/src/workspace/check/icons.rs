//! `NOTOLIBRA_PANES_TEST=icons`: pictures of the places the app draws icons,
//! for comparison with `scripts/native-editor/capture-electron-icons.mjs`'s
//! (native/README.md, Icons). The window is set to the Electron capture's
//! 1400 × 900 and the scratch vault gets the same notes
//! (`scripts/native-editor/fixtures/icons`), so the two sets line up state
//! for state: `default`, `three-tabs`, `tab-hover`, `pane-menu`,
//! `note-menu`, `explorer-menu`, `explorer-folder`, `toggle-menu`,
//! `settings-<category>`, `settings-search`, `settings-empty`,
//! `block-chooser`, `mentions`, `embed` (the Electron `embed-hover`) and
//! `narrow`. Run it alone: it replaces the
//! other checks' notes.

use super::*;
use crate::settings_dialog::{Category, dialog_in};

const FIXTURE: &[(&str, &str)] = &[
    ("Welcome.md", include_str!("../../../../../../scripts/native-editor/fixtures/icons/Welcome.md")),
    ("Practice.md", include_str!("../../../../../../scripts/native-editor/fixtures/icons/Practice.md")),
    ("Reference.md", include_str!("../../../../../../scripts/native-editor/fixtures/icons/Reference.md")),
    ("Projects/Plan.md", include_str!("../../../../../../scripts/native-editor/fixtures/icons/Projects/Plan.md")),
];
const LANDSCAPE: &[u8] = include_bytes!("../../../../../../scripts/native-editor/fixtures/embeds/Assets/landscape.png");

async fn frames(run: &Run, count: usize, cx: &mut AsyncApp) {
    for _ in 0..count {
        run.nudge(cx);
        run.draw();
        run.wait(40, cx).await;
    }
}

/// A click through gpui's dispatch (right clicks can't go through AppKit's
/// synthetic events; README, File explorer check).
fn click(run: &Run, at: Point<Pixels>, button: MouseButton, cx: &mut AsyncApp) {
    let _ = run.window.update(cx, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
    });
    run.draw();
}

fn hover(run: &Run, at: Point<Pixels>, cx: &mut AsyncApp) {
    let _ = run.window.update(cx, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }), cx);
    });
    run.draw();
}

fn park(run: &Run) {
    run.mouse(mac::MouseKind::Moved, 700., 880.);
    run.draw();
}

fn note_pane(run: &Run, title: &str, cx: &mut AsyncApp) -> Option<(String, Entity<crate::note_pane::NotePane>)> {
    run.read(cx, |ws, _| {
        let id = ws.pane_titled(title).into_iter().next()?;
        match ws.contents.get(&id) {
            Some(PaneContent::Note(note)) => Some((id, note.clone())),
            _ => None,
        }
    })
}

/// The window rectangle of a pane's content, below its 40px header.
fn pane_rect(run: &Run, pane: &str, cx: &mut AsyncApp) -> Option<(f32, f32, f32, f32)> {
    run.read(cx, |ws, _| {
        let group = ws.layout.group_of(pane)?.id.clone();
        let rect = ws.group_rect(&group)?;
        let origin = ws.drag.origin();
        Some((rect.x as f32 + f32::from(origin.x), rect.y as f32 + f32::from(origin.y), rect.width as f32, rect.height as f32))
    })
}

pub(super) async fn icons(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    if !(vault.starts_with(std::env::temp_dir()) || vault.starts_with("/tmp") || vault.starts_with("/private/tmp")) {
        check.ok("icons: a scratch vault", false, vault.display());
        return;
    }
    for (name, text) in FIXTURE {
        let file = vault.join(name);
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&vault));
        let _ = std::fs::write(file, text);
    }
    let _ = std::fs::write(vault.join("landscape.png"), LANDSCAPE);
    mac::set_content_size(run.ns(), 1400., 900.);
    // The notes again from disk, and the explorer's next listing.
    super::reset(run, cx).await;
    frames(run, 60, cx).await;
    park(run);
    frames(run, 5, cx).await;
    run.shot("default");

    // Three kept tabs with Welcome active, then Practice hovered.
    run.act(cx, |ws, window, cx| {
        for name in ["Practice.md", "Reference.md", "Welcome.md"] {
            ws.open_file(&vault.join(name), true, window, cx);
        }
    });
    run.settle(60, cx).await;
    frames(run, 10, cx).await;
    run.shot("three-tabs");
    if let Some((x, y)) = run.read(cx, |ws, _| ws.pane_titled("Practice").first().and_then(|p| ws.tab_center(p))) {
        hover(run, point(px(x), px(y)), cx);
        frames(run, 3, cx).await;
        run.shot("tab-hover");
        park(run);
    }

    // The pane menu, from the note group's header ⋯ (as the `shots` step).
    if let Some((x, y)) = run.read(cx, |ws, _| {
        let group = super::note_group(ws, "Welcome")?;
        let rect = ws.group_rect(&group)?;
        let inset = if (rect.x + rect.width) >= ws.layout.grid.width - 0.5 { 38. } else { 0. };
        Some(((rect.x + rect.width) as f32 - 4. - 14. - inset + f32::from(ws.drag.origin().x), rect.y as f32 + 19.5))
    }) {
        run.mouse(mac::MouseKind::Down, x, y);
        run.mouse(mac::MouseKind::Up, x, y);
        frames(run, 4, cx).await;
        run.shot("pane-menu");
        run.key(53, "\u{1b}", 0);
        frames(run, 2, cx).await;
    }

    // The note header's ⋯: 26px at the toolbar's right, 16px in.
    if let Some((id, _)) = note_pane(run, "Welcome", cx)
        && let Some((x, y, width, _)) = pane_rect(run, &id, cx)
    {
        let at = point(px(x + width - 16. - 13.), px(y + 40. + 18.));
        click(run, at, MouseButton::Left, cx);
        frames(run, 4, cx).await;
        run.shot("note-menu");
        run.key(53, "\u{1b}", 0);
        frames(run, 2, cx).await;
    }

    // The explorer's context menu on Practice, then Projects expanded.
    let files = run.read(cx, |ws, _| ws.first_files());
    if let Some(files) = files {
        if let Some(at) = cx.update(|cx| files.read(cx).row_center_for_test("Practice.md")) {
            click(run, at, MouseButton::Right, cx);
            frames(run, 6, cx).await;
            run.shot("explorer-menu");
            run.key(53, "\u{1b}", 0);
            frames(run, 2, cx).await;
        } else {
            check.ok("icons: the explorer lists Practice.md", false, "no row");
        }
        if let Some(at) = cx.update(|cx| files.read(cx).row_center_for_test("Projects")) {
            click(run, at, MouseButton::Left, cx);
            park(run);
            frames(run, 6, cx).await;
            run.shot("explorer-folder");
        }
    }

    // The left pane toggle's target menu.
    run.act(cx, |_, window, cx| {
        let at = point(px(4. + 17.), px(48. + 16.));
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers: Modifiers::default(), click_count: 1 }), cx);
    });
    frames(run, 6, cx).await;
    run.shot("toggle-menu");
    run.key(53, "\u{1b}", 0);
    frames(run, 2, cx).await;

    // Settings: the categories, a search and an empty one.
    let _ = run.window.update(cx, |_, window, cx| crate::settings_dialog::open_in(window, cx));
    frames(run, 4, cx).await;
    if let Some(dialog) = run.window.update(cx, |_, window, cx| dialog_in(window, cx)).ok().flatten() {
        run.mouse(mac::MouseKind::Moved, 2., 2.);
        for category in Category::ALL {
            let _ = run.window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_category(category, window, cx)));
            frames(run, 3, cx).await;
            let slug: String = category.label().to_lowercase().chars().map(|c| if c.is_ascii_alphabetic() { c } else { '-' }).collect::<String>().split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
            run.shot(&format!("settings-{slug}"));
        }
        for (query, name) in [("font", "settings-search"), ("zzzz", "settings-empty")] {
            let _ = run.window.update(cx, |_, window, cx| dialog.update(cx, |d, cx| d.set_query_for_test(query, window, cx)));
            frames(run, 3, cx).await;
            run.shot(name);
        }
        let _ = run.window.update(cx, |_, window, cx| crate::settings_dialog::close_for_test(window, cx));
        frames(run, 3, cx).await;
    } else {
        check.ok("icons: Settings opens", false, "no dialog");
    }

    // The block chooser: `((` on a new line at the end of Practice.
    run.act(cx, |ws, window, cx| ws.open_file(&vault.join("Practice.md"), true, window, cx));
    run.settle(30, cx).await;
    frames(run, 10, cx).await;
    if let Some((_, note)) = note_pane(run, "Practice", cx) {
        let editor = cx.update(|cx| note.read(cx).editor());
        let end = cx.update(|cx| editor.read(cx).text().len() as u32);
        let _ = run.window.update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| editor.place_caret_for_test(end, cx));
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        });
        frames(run, 2, cx).await;
        for (code, ch) in [(36u16, "\r"), (25, "("), (25, "(")] {
            mac::post_key(run.ns(), true, code, ch);
            mac::post_key(run.ns(), false, code, ch);
            run.draw();
        }
        frames(run, 15, cx).await;
        let open = cx.update(|cx| editor.read(cx).block_chooser().is_some());
        check.ok("icons: (( opens the block chooser", open, "closed");
        run.shot("block-chooser");
        run.key(53, "\u{1b}", 0);
        frames(run, 3, cx).await;
        // Escape keeps the `((`; take back the typing.
        for _ in 0..3 {
            run.key(6, "z", mac::CMD);
        }
        frames(run, 3, cx).await;
    }

    // Welcome's mentions, scrolled into view.
    run.act(cx, |ws, window, cx| ws.open_file(&vault.join("Welcome.md"), true, window, cx));
    run.settle(30, cx).await;
    if let Some((_, note)) = note_pane(run, "Welcome", cx) {
        let editor = cx.update(|cx| note.read(cx).editor());
        let _ = cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(100_000.), cx)));
        park(run);
        frames(run, 10, cx).await;
        run.shot("mentions");
        // The table and the block embed, scrolled as far as the Electron
        // capture's `embed-hover` (its `embedScroll`).
        let scroll = std::env::var("NOTOLIBRA_ICONS_EMBED_SCROLL").ok().and_then(|s| s.parse().ok()).unwrap_or(553.);
        let _ = cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(scroll), cx)));
        frames(run, 10, cx).await;
        run.shot("embed");
        let _ = cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(0.), cx)));
        frames(run, 3, cx).await;
    }

    // Narrow: icon tabs, Practice hovered for its close badge.
    run.act(cx, |ws, window, cx| {
        if let Some(group) = super::note_group(ws, "Welcome") {
            let width = ws.group_rect(&group).map_or(0., |r| r.width);
            ws.resize_edge(&group, Edge::Right, 300. - width, window, cx);
        }
    });
    run.settle(60, cx).await;
    frames(run, 5, cx).await;
    if let Some((x, y)) = run.read(cx, |ws, _| ws.pane_titled("Practice").first().and_then(|p| ws.tab_center(p))) {
        log::info!("panes: icons: hovering Practice's icon tab at {x}, {y}");
        hover(run, point(px(x), px(y)), cx);
        frames(run, 3, cx).await;
    }
    run.shot("narrow");
    park(run);
    check.ok("icons: pictures taken", true, "");
}
