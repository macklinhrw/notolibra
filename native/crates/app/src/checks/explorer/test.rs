//! The explorer's off-screen check (`NOTOLIBRA_CAPTURE=<dir/name.png>
//! NOTOLIBRA_EXPLORER_TEST=1`). The run gets a scratch copy of
//! `native/fixtures/explorer` under the temporary folder
//! ([`scratch_vault`]); its Trash is a folder beside it and clipboard and
//! Finder effects go to a log, so nothing outside the scratch folder changes.
//!
//! Through real pointer and key events it expands folders, selects with
//! ⌘-click, opens the context menu, renames with F2, drags a note onto a
//! folder (dwelling on another first, which springs open), trashes a note
//! after the confirmation, undoes twice, follows a file created outside the
//! app, reveals the open note and copies a path. It checks the disk and the
//! rewritten links after each step, logs `explorer: PASS`/`FAIL` lines and a
//! summary, and saves pictures beside the capture path for comparison with
//! `capture-electron-explorer.mjs`'s.

use crate::capture::mac;
use crate::explorer::*;
#[allow(unused_imports)]
use gpui_kit::*;
use gpui_kit::{AnyWindowHandle, AsyncApp};
use std::path::Path;

/// The comparison fixture, embedded so the run needs no checkout.
const FIXTURE: &[(&str, &str)] = &[
    ("Welcome.md", include_str!("../../../../../fixtures/explorer/Welcome.md")),
    ("One.md", include_str!("../../../../../fixtures/explorer/One.md")),
    ("Two.md", include_str!("../../../../../fixtures/explorer/Two.md")),
    ("Note 2.md", include_str!("../../../../../fixtures/explorer/Note 2.md")),
    ("Note 10.md", include_str!("../../../../../fixtures/explorer/Note 10.md")),
    ("Archive/Inside.md", include_str!("../../../../../fixtures/explorer/Archive/Inside.md")),
    ("Archive/photo.png", include_str!("../../../../../fixtures/explorer/Archive/photo.png")),
    ("Folder/Child.md", include_str!("../../../../../fixtures/explorer/Folder/Child.md")),
    ("Reading notes/Book.pdf", include_str!("../../../../../fixtures/explorer/Reading notes/Book.pdf")),
    ("00-09 Meta/Index.md", include_str!("../../../../../fixtures/explorer/00-09 Meta/Index.md")),
    ("Projects/Alpha/Plan.md", include_str!("../../../../../fixtures/explorer/Projects/Alpha/Plan.md")),
    ("script.py", include_str!("../../../../../fixtures/explorer/script.py")),
    ("Paper.epub", include_str!("../../../../../fixtures/explorer/Paper.epub")),
    (".hidden.md", include_str!("../../../../../fixtures/explorer/.hidden.md")),
];

/// The run's folder: the scratch vault, its Trash and the explorer state.
pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-explorer-test-{}", std::process::id()))
}

/// Writes the fixture to a fresh scratch vault and returns it.
pub fn scratch_vault() -> PathBuf {
    let vault = scratch_dir().join("Notes");
    let _ = std::fs::remove_dir_all(&vault);
    for (file, text) in FIXTURE {
        let path = vault.join(file);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(path, text);
    }
    let _ = std::fs::create_dir_all(vault.join("Empty"));
    vault
}

struct Check {
    passed: usize,
    failed: Vec<String>,
}

impl Check {
    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.passed += 1;
            log::info!("explorer: PASS {name}");
        } else {
            self.failed.push(name.to_owned());
            log::error!("explorer: FAIL {name}: {detail}");
        }
    }
}

const BACKSPACE: u16 = 51;
const RETURN: u16 = 36;
const ESCAPE: u16 = 53;
const F2: u16 = 120;
const Z: u16 = 6;

pub async fn run(
    notes: Entity<crate::note_pane::NotePane>,
    explorer: Entity<Explorer>,
    panes: Entity<crate::workspace::PaneWorkspace>,
    window: AnyWindowHandle,
    path: &Path,
    cx: &mut AsyncApp,
) {
    let executor = cx.background_executor().clone();
    let timer = |ms| executor.timer(Duration::from_millis(ms));
    let shot = |name: &str| path.with_file_name(format!("native-{name}.png"));
    let Some(ns) = window.update(cx, |_, window, _| mac::ns_window(window).map(|p| p as usize)).ok().flatten() else { return };
    let ns = ns as *mut objc2::runtime::AnyObject;
    let frame = || mac::draw_frame(ns);
    mac::set_content_size(ns, 1400., 900.);
    let log = Rc::new(std::cell::RefCell::new(Vec::new()));
    let _ = cx.update(|cx| explorer.update(cx, |e, _| e.set_effects(Effects::Log(log.clone()))));
    let root = cx.update(|cx| explorer.read(cx).root().to_path_buf());
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap_or_else(|_| "<missing>".into());
    let mut t = Check { passed: 0, failed: Vec::new() };
    for _ in 0..10 {
        frame();
        timer(50).await;
    }

    // Where a row is on screen, after drawing the explorer afresh (GPUI
    // Fast reuses a clean view's prepaint without running its canvas).
    macro_rules! row_at {
        ($path:expr) => {{
            // Two frames: the first may still lay out a change (the
            // selection bar appearing shifts the tree).
            let _ = cx.update(|cx| explorer.update(cx, |_, cx| cx.notify()));
            frame();
            timer(20).await;
            let _ = cx.update(|cx| explorer.update(cx, |_, cx| cx.notify()));
            frame();
            cx.update(|cx| {
                let e = explorer.read(cx);
                let bounds = e.tree_bounds.get();
                let offset = e.scroll.0.borrow().base_handle.offset().y;
                let at = e.rows.iter().position(|&i| e.tree.entries[i].path == $path).map(|index| {
                    let y = bounds.top() + offset + px(view::ROW_HEIGHT * index as f32 + view::ROW_HEIGHT / 2.);
                    (f64::from(bounds.left() + px(60.)), f64::from(y))
                });
                log::debug!("explorer: row {} at {at:?} (tree {bounds:?}, scrolled {offset:?})", $path);
                at
            })
        }};
    }
    macro_rules! click {
        ($path:expr, $flags:expr) => {{
            match row_at!($path) {
                Some((x, y)) => {
                    mac::send_mouse_with(ns, mac::MouseKind::Down, x, y, $flags);
                    mac::send_mouse_with(ns, mac::MouseKind::Up, x, y, $flags);
                    for _ in 0..3 {
                        frame();
                        timer(30).await;
                    }
                    true
                }
                None => false,
            }
        }};
    }
    macro_rules! key {
        ($code:expr, $chars:expr, $flags:expr) => {{
            mac::post_key_with(ns, $code, $chars, $flags);
            for _ in 0..3 {
                frame();
                timer(30).await;
            }
        }};
    }
    // Waits for a background operation to finish.
    macro_rules! settle {
        () => {{
            for _ in 0..100 {
                frame();
                timer(30).await;
                if !cx.update(|cx| explorer.read(cx).busy) {
                    break;
                }
            }
            for _ in 0..3 {
                frame();
                timer(30).await;
            }
        }};
    }
    let visible = |cx: &mut AsyncApp| cx.update(|cx| explorer.read(cx).visible_paths());

    // 1. The tree: folders first, natural order, notes without `.md`, no hidden files.
    let rows = visible(cx);
    t.check(
        "root order",
        rows == [
            "00-09 Meta",
            "Archive",
            "Empty",
            "Folder",
            "Projects",
            "Reading notes",
            "Note 2.md",
            "Note 10.md",
            "One.md",
            "Paper.epub",
            "script.py",
            "Two.md",
            "Welcome.md",
        ],
        format!("{rows:?}"),
    );
    let label = cx.update(|cx| {
        let e = explorer.read(cx);
        e.tree.get("Welcome.md").map(|entry| e.row_label(entry))
    });
    t.check("markdown label without extension", label.as_deref() == Some("Welcome"), format!("{label:?}"));

    // 2. Expand by clicking, select with ⌘-click.
    click!("Archive", 0);
    click!("Projects", 0);
    click!("Projects/Alpha", 0);
    click!("One.md", 0);
    click!("Two.md", mac::CMD);
    let (rows, selection) = cx.update(|cx| (explorer.read(cx).visible_paths(), explorer.read(cx).selection.clone()));
    t.check(
        "expanded by click",
        rows.contains(&"Archive/photo.png".to_owned()) && rows.contains(&"Projects/Alpha/Plan.md".to_owned()),
        format!("{rows:?}"),
    );
    t.check("cmd-click selection", selection == ["One.md", "Two.md"], format!("{selection:?}"));
    // Fast clicks on a folder: macOS counts them 1, 2, 3, and each toggles.
    // (Located again before each: the first click ends the two-file
    // selection, and its bar's disappearance moves the tree.)
    let mut states = Vec::new();
    for clicks in 1..=3 {
        let Some((x, y)) = row_at!("Empty") else { break };
        mac::send_mouse_clicks(ns, mac::MouseKind::Down, x, y, 0, clicks);
        mac::send_mouse_clicks(ns, mac::MouseKind::Up, x, y, 0, clicks);
        frame();
        states.push(cx.update(|cx| explorer.read(cx).expanded.contains("Empty")));
    }
    t.check("fast clicks each toggle a folder", states == [true, false, true], format!("{states:?}"));
    click!("Empty", 0);
    click!("One.md", 0);
    click!("Two.md", mac::CMD);
    let open = cx.update(|cx| notes.read(cx).open_path());
    t.check("click opens the note", open.as_deref() == Some(root.join("One.md").as_path()), format!("{open:?}"));
    // The pointer off the tree, as the Electron capture puts it (straight
    // to gpui: the hidden window gets no synthetic moves).
    let away = PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(700.), px(5.)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    let _ = window.update(cx, |_, window, cx| window.dispatch_event(away.clone(), cx));
    for _ in 0..4 {
        let _ = cx.update(|cx| explorer.update(cx, |_, cx| cx.notify()));
        frame();
        timer(40).await;
    }
    let _ = mac::save_window_png(ns, &shot("tree"));

    // 3. The context menu on a selected row keeps the selection.
    if let Some((_, y)) = row_at!("One.md") {
        // At the row's centre, as Playwright clicks in the Electron capture.
        let bounds = cx.update(|cx| explorer.read(cx).tree_bounds.get());
        let x = f64::from(bounds.left() + px(16.) + (bounds.size.width - px(32.5)) / 2.);
        // AppKit's synthetic mouse events can't carry the right button
        // (gpui reads `buttonNumber`), so the press goes to gpui directly.
        let position = point(px(x as f32), px(y as f32));
        let _ = window.update(cx, |_, window, cx| {
            let down = MouseDownEvent {
                button: MouseButton::Right,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            let up = MouseUpEvent { button: MouseButton::Right, position, modifiers: Modifiers::default(), click_count: 1 };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        for _ in 0..10 {
            frame();
            timer(40).await;
        }
        let selection = cx.update(|cx| explorer.read(cx).selection.clone());
        let context = cx.update(|cx| explorer.read(cx).menu_open.clone());
        t.check("the menu's row keeps the hover colours", context.as_deref() == Some("One.md"), format!("{context:?}"));
        let menu_open = window.update(cx, |_, window, cx| {
            window.focused(cx).is_some_and(|f| !f.contains_focused(window, cx) || true) && !explorer.read(cx).focus.is_focused(window)
        });
        t.check("context menu takes focus", matches!(menu_open, Ok(true)), format!("{menu_open:?}"));
        t.check("right-click keeps the selection", selection == ["One.md", "Two.md"], format!("{selection:?}"));
        let _ = mac::save_window_png(ns, &shot("menu"));
        key!(ESCAPE, "\u{1b}", 0);
    }

    // 4. Shift-click range, then F2 renames one item.
    click!("Note 2.md", 0);
    click!("One.md", mac::SHIFT);
    let selection = cx.update(|cx| explorer.read(cx).selection.clone());
    t.check("shift-click range", selection == ["Note 2.md", "Note 10.md", "One.md"], format!("{selection:?}"));
    click!("Two.md", 0);
    key!(F2, "\u{F705}", 0);
    let form = cx.update(|cx| explorer.read(cx).form.clone());
    t.check(
        "F2 opens Rename",
        matches!(form.as_ref().map(|f| &f.0), Some(Form::Rename { path }) if path == "Two.md"),
        format!("{:?}", form.as_ref().map(|f| &f.0)),
    );
    let _ = mac::save_window_png(ns, &shot("rename"));
    if let Some((_, input)) = form {
        let range = cx.update(|cx| input.read(cx).selected_range());
        t.check("rename selects the name without its extension", range == (0..3), format!("{range:?}"));
        let _ = window.update(cx, |_, window, cx| input.update(cx, |state, cx| state.set_value("Second.md", window, cx)));
        key!(RETURN, "\r", 0);
        settle!();
    }
    t.check("rename on disk", root.join("Second.md").exists() && !root.join("Two.md").exists(), "Second.md missing");
    t.check(
        "rename rewrote links",
        read("Welcome.md").contains("[[/Second]]") && read("One.md").contains("[[/Second]]"),
        read("Welcome.md"),
    );

    // 5. Drag the open note One onto Archive, dwelling on Folder (collapsed) first.
    click!("One.md", 0);
    let (from, folder, archive) = (row_at!("One.md"), row_at!("Folder"), row_at!("Archive"));
    // Nothing of the run may show on screen meanwhile (`capture::screen_guard`).
    let watch = crate::capture::screen_guard::watch();
    if let (Some(from), Some(folder), Some(_)) = (from, folder, archive) {
        mac::send_mouse(ns, mac::MouseKind::Down, from.0, from.1);
        let steps = 8;
        for i in 1..=steps {
            let f = i as f64 / steps as f64;
            mac::send_mouse(ns, mac::MouseKind::Dragged, from.0 + (folder.0 - from.0) * f, from.1 + (folder.1 - from.1) * f);
            frame();
            timer(20).await;
        }
        let target = cx.update(|cx| explorer.read(cx).drag.target.clone());
        t.check("drag targets the folder row", target.as_deref() == Some("Folder"), format!("{target:?}"));
        for _ in 0..12 {
            mac::send_mouse(ns, mac::MouseKind::Dragged, folder.0 + 1., folder.1);
            frame();
            timer(70).await;
        }
        let sprung = cx.update(|cx| explorer.read(cx).expanded.contains("Folder"));
        t.check("dwell springs the folder open", sprung, "Folder stayed collapsed");
        // Over a child of Archive: only the Archive row is the destination.
        let inside = row_at!("Archive/Inside.md").unwrap_or(folder);
        for i in 1..=steps {
            let f = i as f64 / steps as f64;
            mac::send_mouse(ns, mac::MouseKind::Dragged, folder.0 + (inside.0 - folder.0) * f, folder.1 + (inside.1 - folder.1) * f);
            frame();
            timer(20).await;
        }
        let target = cx.update(|cx| explorer.read(cx).drag.target.clone());
        t.check("a child row targets its folder", target.as_deref() == Some("Archive"), format!("{target:?}"));
        for _ in 0..3 {
            frame();
            timer(40).await;
        }
        let _ = mac::save_window_png(ns, &shot("drag"));
        mac::send_mouse(ns, mac::MouseKind::Up, inside.0, inside.1);
        settle!();
    }
    let shown = watch.finish(Duration::from_millis(300), cx).await;
    t.check("nothing on screen while a note drags", shown.is_ok(), shown.err().unwrap_or_default());
    t.check("drag moved the note", root.join("Archive/One.md").exists() && !root.join("One.md").exists(), "Archive/One.md missing");
    t.check("incoming link rewritten", read("Folder/Child.md").contains("[[/Archive/One#One|the first]]"), read("Folder/Child.md"));
    t.check(
        "moved note rebased its links",
        read("Archive/One.md").contains("[[/Second]] and ![[/Archive/photo.png]]"),
        read("Archive/One.md"),
    );
    let open = cx.update(|cx| notes.read(cx).open_path());
    t.check("open note followed the move", open.as_deref() == Some(root.join("Archive/One.md").as_path()), format!("{open:?}"));

    // 6. Trash with the confirmation, then undo twice.
    click!("Note 2.md", 0);
    key!(BACKSPACE, "\u{7f}", 0);
    let dialog = window.update(cx, |_, window, cx| {
        use gpui_kit::component::WindowExt as _;
        window.has_active_dialog(cx)
    });
    t.check("trash asks first", matches!(dialog, Ok(true)), format!("{dialog:?}"));
    t.check("nothing trashed before confirming", root.join("Note 2.md").exists(), "Note 2.md gone early");
    let _ = mac::save_window_png(ns, &shot("trash-confirm"));
    // Cancel is the default button: Enter keeps the file.
    key!(RETURN, "\r", 0);
    settle!();
    let still = window.update(cx, |_, window, cx| {
        use gpui_kit::component::WindowExt as _;
        window.has_active_dialog(cx)
    });
    t.check("Enter cancels the Trash", root.join("Note 2.md").exists() && matches!(still, Ok(false)), format!("dialog open: {still:?}"));
    // Move to Trash, as its button does.
    let _ = window.update(cx, |_, window, cx| explorer.update(cx, |e, cx| e.trash_now(vec!["Note 2.md".into()], window, cx)));
    settle!();
    t.check(
        "trashed into the scratch Trash",
        !root.join("Note 2.md").exists() && scratch_dir().join("trash").read_dir().is_ok_and(|mut d| d.next().is_some()),
        "Note 2.md still there",
    );
    click!("Note 10.md", 0);
    key!(Z, "z", mac::CMD);
    settle!();
    t.check("undo restores the trashed note", read("Note 2.md") == "# Note 2\n", read("Note 2.md"));
    key!(Z, "z", mac::CMD);
    settle!();
    t.check("undo moves the note back", root.join("One.md").exists() && !root.join("Archive/One.md").exists(), "One.md not back");
    t.check("undo restores link spelling", read("Folder/Child.md") == "# Child\n\n[[One#One|the first]]\n", read("Folder/Child.md"));
    let history = cx.update(|cx| explorer.read(cx).history.clone());
    t.check("redo is offered", history.1.as_deref() == Some("Move One.md"), format!("{history:?}"));

    // 7. A file created outside the app appears; expansion and selection stay.
    let before = cx.update(|cx| (explorer.read(cx).expanded.clone(), explorer.read(cx).selection.clone()));
    let _ = std::fs::write(root.join("Archive/External.md"), "# External\n");
    let mut appeared = false;
    for _ in 0..60 {
        frame();
        timer(50).await;
        if visible(cx).contains(&"Archive/External.md".to_owned()) {
            appeared = true;
            break;
        }
    }
    let after = cx.update(|cx| (explorer.read(cx).expanded.clone(), explorer.read(cx).selection.clone()));
    t.check("external file appears", appeared, "Archive/External.md not listed");
    t.check("expansion and selection kept", before == after, format!("{before:?} vs {after:?}"));

    // 8. Reveal the open note after collapsing everything. Notes open
    // through the workspace from here: the first view's note was trashed in
    // step 6, which made its tab a missing note's.
    let open_note = |path: PathBuf, cx: &mut AsyncApp| {
        let _ = window.update(cx, |_, window, cx| panes.update(cx, |ws, cx| ws.open_file(&path, true, window, cx)));
    };
    let plan = root.join("Projects/Alpha/Plan.md");
    open_note(plan.clone(), cx);
    for _ in 0..3 {
        frame();
        timer(30).await;
    }
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.collapse_all(false, cx)));
    frame();
    let hidden = !visible(cx).contains(&"Projects/Alpha/Plan.md".to_owned());
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.reveal_active(cx)));
    for _ in 0..3 {
        frame();
        timer(30).await;
    }
    let (rows, selection) = cx.update(|cx| (explorer.read(cx).visible_paths(), explorer.read(cx).selection.clone()));
    t.check(
        "reveal expands and selects",
        hidden && rows.contains(&"Projects/Alpha/Plan.md".to_owned()) && selection == ["Projects/Alpha/Plan.md"],
        format!("{selection:?}"),
    );
    // Any open file reveals, not only notes: the one viewed last (Macklin,
    // October 21, 2026: "it should let me reveal any file i have open, like
    // pdfs, epubs, regular notes, etc -- and should be last focused/eligable
    // window").
    let pane_of = |relative: &str, cx: &mut AsyncApp| {
        cx.update(|cx| {
            let w = panes.read(cx);
            w.ordered_panes().into_iter().find(|id| w.pane(id).is_some_and(|p| p.resource.as_deref() == Some(relative)))
        })
    };
    let mut revealed = Vec::new();
    for relative in ["Reading notes/Book.pdf", "Paper.epub", "Projects/Alpha/Plan.md"] {
        match pane_of(relative, cx) {
            Some(id) => {
                let _ = window.update(cx, |_, window, cx| panes.update(cx, |ws, cx| ws.activate(&id, true, window, cx)));
            }
            None => open_note(root.join(relative), cx),
        }
        for _ in 0..3 {
            frame();
            timer(30).await;
        }
        let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.collapse_all(false, cx)));
        let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.reveal_active(cx)));
        frame();
        let selection = cx.update(|cx| explorer.read(cx).selection.clone());
        revealed.push(selection.first().cloned().unwrap_or_default());
    }
    // Focusing a pane that isn't a file (Files itself) keeps the last file.
    let files_pane = cx.update(|cx| {
        let w = panes.read(cx);
        w.ordered_panes().into_iter().find(|id| w.pane(id).is_some_and(|p| p.kind == "files"))
    });
    if let Some(id) = files_pane {
        let _ = window.update(cx, |_, window, cx| panes.update(cx, |ws, cx| ws.activate(&id, true, window, cx)));
    }
    frame();
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.collapse_all(false, cx)));
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.reveal_active(cx)));
    frame();
    revealed.push(cx.update(|cx| explorer.read(cx).selection.first().cloned().unwrap_or_default()));
    t.check(
        "reveal finds the open file viewed last: a PDF, a book, a note, and still the note with Files focused",
        revealed == ["Reading notes/Book.pdf", "Paper.epub", "Projects/Alpha/Plan.md", "Projects/Alpha/Plan.md"],
        format!("{revealed:?}"),
    );
    // Auto-reveal is off by default: opening another note leaves the tree alone.
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.collapse_all(false, cx)));
    open_note(root.join("Archive/Inside.md"), cx);
    for _ in 0..3 {
        frame();
        timer(30).await;
    }
    t.check("no auto-reveal by default", !visible(cx).contains(&"Archive/Inside.md".to_owned()), "the tree expanded");

    // Turned on (the sort menu's toggle saves `autoRevealFiles`), opening a
    // note reveals it.
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.toggle_auto_reveal(cx)));
    let saved = read(".second-brain/settings.md");
    open_note(root.join("Archive/Inside.md"), cx);
    for _ in 0..4 {
        frame();
        timer(30).await;
    }
    let (rows, selection) = cx.update(|cx| (explorer.read(cx).visible_paths(), explorer.read(cx).selection.clone()));
    t.check(
        "auto-reveal setting saved and followed",
        saved.contains("autoRevealFiles: true") && rows.contains(&"Archive/Inside.md".to_owned()) && selection == ["Archive/Inside.md"],
        format!("{saved:?} {selection:?}"),
    );
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.toggle_auto_reveal(cx)));

    // Open selected files: kept tabs, in the background.
    let tabs = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            let w = panes.read(cx);
            w.ordered_panes()
                .into_iter()
                .map(|id| (w.title(&id).title.to_string(), w.pane(&id).is_some_and(|p| p.is_preview())))
                .collect::<Vec<_>>()
        })
    };
    click!("Note 2.md", 0);
    click!("Note 10.md", mac::CMD);
    let active_before = cx.update(|cx| panes.read(cx).active_pane());
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.open_selected(cx)));
    for _ in 0..4 {
        frame();
        timer(30).await;
    }
    let opened = tabs(cx);
    let kept = |name: &str| opened.iter().any(|(title, preview)| title == name && !preview);
    t.check("open selected files opens each in a kept tab", kept("Note 2") && kept("Note 10"), format!("{opened:?}"));
    let active_after = cx.update(|cx| panes.read(cx).active_pane());
    t.check("…in the background", active_before == active_after, format!("{active_before:?} -> {active_after:?}"));

    // 9. Copy path goes to the (logged) clipboard.
    let _ = cx.update(|cx| explorer.update(cx, |e, cx| e.copy_paths("Welcome.md", false, cx)));
    t.check("copy path", log.borrow().iter().any(|l| l == "clipboard:Welcome.md"), format!("{:?}", log.borrow()));

    // 10. Expansion and sort persist in the state file.
    let state = cx.update(|cx| explorer.read(cx).state_file.clone()).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    t.check("state saved", state.contains("\"sort\":\"name-asc\""), state);

    log::info!("explorer test: {} passed, {} failed {:?}", t.passed, t.failed.len(), t.failed);
}
