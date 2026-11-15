//! `NOTOLIBRA_EPUB_TEST=library`: the Books library's folders (`books.rs`,
//! `shelf.rs`) on a scratch library of copies of the fixture book, filed
//! the way real libraries are (a sort prefix, a one-folder chain, wrapper
//! folders, a numbered series, a book outside any folder). Sidebar rows
//! are clicked with real pointer events; the subfolders switch, search
//! (in a folder, then everywhere) and Go to folder are driven through the
//! pane. Pictures: `library-home`, `-folder`, `-series`, `-nested`, `-goto`
//! and `-narrow`.
//!
//! `NOTOLIBRA_EPUB_LIBRARY=<folder>` clones a real books folder into the
//! scratch vault instead (its EPUBs, as APFS clones; the folder itself is
//! only read) and
//! saves the same pictures, without the checks. The Books pane is
//! maximized for the pictures.

use crate::checks::epub::check::{BOOK, Check, Run};
use crate::epub::BooksPane;
use crate::epub::books::View;
use gpui_kit::*;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) const SHELF: &[&str] = &[
    "Books/Fiction/0A-Current/Cat's Cradle -- Kurt Vonnegut.epub",
    "Books/Fiction/0A-Current/Hyperion Cantos/Simmons, Dan/Hyperion/Hyperion - Dan Simmons.epub",
    "Books/Fiction/0A-Current/Hyperion Cantos/Simmons, Dan/Endymion/Endymion - Dan Simmons.epub",
    "Books/Fiction/Original Dune series/2 - Dune Messiah - Frank Herbert.epub",
    "Books/Fiction/Original Dune series/1 - Dune - Frank Herbert.epub",
    "Books/Fiction/Unorganized/Anathem -- Neal Stephenson.epub",
    "Books/Philosophy/Meditations -- Marcus Aurelius.epub",
];

const HYPERION: &str = "Books/Fiction/0A-Current/Hyperion Cantos";

fn books(run: &Run, cx: &mut AsyncApp) -> Option<Entity<BooksPane>> {
    cx.update(|cx| run.workspace.read(cx).first_books())
}

fn read<R>(run: &Run, cx: &mut AsyncApp, f: impl FnOnce(&BooksPane) -> R) -> Option<R> {
    let books = books(run, cx)?;
    Some(cx.update(|cx| f(books.read(cx))))
}

fn act(run: &Run, cx: &mut AsyncApp, f: impl FnOnce(&mut BooksPane, &mut Window, &mut Context<BooksPane>)) {
    let Some(books) = books(run, cx) else { return };
    let _ = run.window.update(cx, |_, window, cx| books.update(cx, |books, cx| f(books, window, cx)));
}

/// Draws until `f` holds, for at most `ms`.
async fn until(run: &Run, cx: &mut AsyncApp, ms: u64, f: impl Fn(&BooksPane) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        if read(run, cx, |books| f(books)).unwrap_or(false) {
            return true;
        }
        if let Some(books) = books(run, cx) {
            let _ = cx.update(|cx| books.update(cx, |_, cx| cx.notify()));
        }
        run.draw();
        run.wait(10, cx).await;
    }
    false
}

/// Clicks a sidebar folder row where it was last drawn.
async fn click_row(run: &Run, cx: &mut AsyncApp, path: &str) -> bool {
    run.frames(150, cx).await;
    let Some(bounds) = read(run, cx, |books| books.row_bounds(path)).flatten() else { return false };
    run.mouse(cx, bounds.center(), 1);
    run.frames(150, cx).await;
    true
}

fn paths(cards: Vec<(String, String, String)>) -> Vec<String> {
    cards.into_iter().map(|(path, _, _)| path).collect()
}

pub(super) async fn run(run: &Run, check: &mut Check, vault: &Path, cx: &mut AsyncApp) {
    let real = std::env::var_os("NOTOLIBRA_EPUB_LIBRARY");
    if let Some(folder) = &real {
        // Only the EPUBs, as clones (`fs::copy` clones on APFS).
        let source = Path::new(folder);
        let name = source.file_name().map_or("Library".into(), |n| n.to_string_lossy().into_owned());
        let mut stack = vec![source.to_path_buf()];
        let mut cloned = 0;
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"))
                    && let Ok(relative) = path.strip_prefix(source)
                {
                    let target = vault.join(&name).join(relative);
                    let _ = std::fs::create_dir_all(target.parent().unwrap());
                    cloned += usize::from(std::fs::copy(&path, &target).is_ok());
                }
            }
        }
        log::info!("epub: cloned {cloned} EPUBs from {} into the scratch vault", source.display());
    } else {
        for path in SHELF {
            let target = vault.join(path);
            let _ = std::fs::create_dir_all(target.parent().unwrap());
            let _ = std::fs::copy(vault.join(BOOK), target);
        }
    }
    run.workspace_act(cx, |ws, window, cx| {
        ws.open_books(None, window, cx);
    });
    run.workspace_act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    let listed = until(run, cx, 15000, |books| !books.folders().is_empty() && (real.is_some() || books.folders().len() == 6)).await;
    run.frames(1500, cx).await;
    run.shot("library-home");

    if real.is_some() {
        let first = read(run, cx, |books| books.folders().into_iter().map(|(path, ..)| path).next()).flatten().unwrap_or_default();
        click_row(run, cx, &first).await;
        run.frames(1500, cx).await;
        run.shot("library-folder");
        act(run, cx, |books, _, cx| books.set_nested(true, cx));
        run.frames(1500, cx).await;
        run.shot("library-nested");
        act(run, cx, |books, _, cx| books.set_nested(false, cx));
        let series = read(run, cx, |books| books.folders().into_iter().find(|(.., series)| *series).map(|(path, ..)| path)).flatten();
        if let Some(series) = series {
            act(run, cx, |books, window, cx| books.go(View::Folder(series), window, cx));
            run.frames(1500, cx).await;
            run.shot("library-series");
        }
        act(run, cx, |books, window, cx| {
            books.type_goto("cur", &[], window, cx);
        });
        run.frames(500, cx).await;
        run.shot("library-goto");
        return;
    }

    let expected: Vec<(String, String, usize, bool)> = [
        ("Books/Fiction", "Fiction", 6, false),
        ("Books/Fiction/0A-Current", "Current", 3, false),
        (HYPERION, "Hyperion Cantos", 2, false),
        ("Books/Fiction/Original Dune series", "Original Dune series", 2, true),
        ("Books/Fiction/Unorganized", "Unorganized", 1, false),
        ("Books/Philosophy", "Philosophy", 1, false),
    ]
    .iter()
    .map(|(p, n, t, s)| (p.to_string(), n.to_string(), *t, *s))
    .collect();
    let folders = read(run, cx, |books| books.folders()).unwrap_or_default();
    check.ok(
        "the folders: sort prefix hidden, wrapper folders and a one-folder chain folded, a numbered series",
        listed && folders == expected,
        format!("{folders:?}"),
    );

    let home = read(run, cx, |books| (books.stacks(), books.sections(), books.tree_rows())).unwrap_or_default();
    check.ok(
        "Home shows the top folders as stacks, the book outside them and Recently added",
        home.0 == ["Books/Fiction", "Books/Philosophy"]
            && home.1.first().is_some_and(|(title, books)| title == "Not in a folder" && books == &[BOOK.to_owned()])
            && home.1.get(1).is_some_and(|(title, books)| title == "Recently added" && books.len() == 8)
            && home.2 == ["Books/Fiction", "Books/Philosophy"],
        format!("{home:?}"),
    );

    // A click on a folder opens it and unfolds it; a second folds it.
    let clicked = click_row(run, cx, "Books/Fiction").await;
    let opened =
        read(run, cx, |books| (books.view().clone(), books.stacks(), books.tree_rows())).unwrap_or((View::Home, Vec::new(), Vec::new()));
    check.ok(
        "clicking a folder in the sidebar opens it, with its folders as stacks, and unfolds it",
        clicked
            && opened.0 == View::Folder("Books/Fiction".into())
            && opened.1 == ["Books/Fiction/0A-Current", "Books/Fiction/Original Dune series", "Books/Fiction/Unorganized"]
            && opened.2
                == [
                    "Books/Fiction",
                    "Books/Fiction/0A-Current",
                    "Books/Fiction/Original Dune series",
                    "Books/Fiction/Unorganized",
                    "Books/Philosophy",
                ],
        format!("{clicked} {opened:?}"),
    );
    run.shot("library-folder");
    click_row(run, cx, "Books/Fiction").await;
    let folded = read(run, cx, |books| (books.view().clone(), books.tree_rows())).unwrap_or((View::Home, Vec::new()));
    check.ok(
        "clicking the open folder again folds it",
        folded.0 == View::Folder("Books/Fiction".into()) && folded.1 == ["Books/Fiction", "Books/Philosophy"],
        format!("{folded:?}"),
    );
    click_row(run, cx, "Books/Fiction").await;

    // A series lists in volume order, whatever the order chosen.
    click_row(run, cx, "Books/Fiction/Original Dune series").await;
    let series = read(run, cx, |books| (books.view().clone(), paths(books.cards()))).unwrap_or((View::Home, Vec::new()));
    check.ok(
        "a numbered series lists its books in volume order",
        series.0 == View::Folder("Books/Fiction/Original Dune series".into())
            && series.1
                == [
                    "Books/Fiction/Original Dune series/1 - Dune - Frank Herbert.epub",
                    "Books/Fiction/Original Dune series/2 - Dune Messiah - Frank Herbert.epub",
                ],
        format!("{series:?}"),
    );
    run.frames(800, cx).await;
    run.shot("library-series");

    // Show books in subfolders: folder by folder, named from the folder shown.
    act(run, cx, |books, window, cx| books.go(View::Folder("Books/Fiction".into()), window, cx));
    act(run, cx, |books, _, cx| books.set_nested(true, cx));
    run.frames(800, cx).await;
    let nested = read(run, cx, |books| books.sections().into_iter().map(|(title, books)| (title, books.len())).collect::<Vec<_>>())
        .unwrap_or_default();
    check.ok(
        "Show books in subfolders lists every book inside, folder by folder",
        nested
            == [
                ("Current".to_owned(), 1),
                ("Current › Hyperion Cantos".to_owned(), 2),
                ("Original Dune series".to_owned(), 2),
                ("Unorganized".to_owned(), 1),
            ],
        format!("{nested:?}"),
    );
    run.shot("library-nested");
    act(run, cx, |books, _, cx| books.set_nested(false, cx));

    // Search: the folder shown, then every book.
    act(run, cx, |books, window, cx| books.type_search("dune", false, window, cx));
    let dune = read(run, cx, |books| paths(books.cards())).unwrap_or_default();
    act(run, cx, |books, window, cx| books.type_search("meditations", false, window, cx));
    let outside = read(run, cx, |books| paths(books.cards())).unwrap_or_default();
    act(run, cx, |books, window, cx| books.type_search("meditations", true, window, cx));
    let everywhere = read(run, cx, |books| paths(books.cards())).unwrap_or_default();
    check.ok(
        "search looks in the folder shown, and Search all books everywhere",
        dune.len() == 2
            && dune.iter().all(|p| p.contains("Dune"))
            && outside.is_empty()
            && everywhere == ["Books/Philosophy/Meditations -- Marcus Aurelius.epub"],
        format!("{dune:?} {outside:?} {everywhere:?}"),
    );
    act(run, cx, |books, window, cx| books.type_search("", false, window, cx));

    // Go to folder: a name's start first; Enter opens it and unfolds its trail.
    act(run, cx, |books, window, cx| books.go(View::Home, window, cx));
    let mut found = Vec::new();
    act(run, cx, |books, window, cx| found = books.type_goto("cur", &[], window, cx));
    run.frames(500, cx).await;
    run.shot("library-goto");
    let mut hyper = Vec::new();
    act(run, cx, |books, window, cx| {
        hyper = books.type_goto("hyper", &[ui::InputKey::Enter { secondary: false, shift: false }], window, cx)
    });
    run.frames(300, cx).await;
    let went = read(run, cx, |books| (books.view().clone(), books.tree_rows())).unwrap_or((View::Home, Vec::new()));
    check.ok(
        "Go to folder finds folders by name, and Enter opens one with its trail unfolded",
        found.first().map(String::as_str) == Some("Books/Fiction/0A-Current")
            && hyper == [HYPERION]
            && went.0 == View::Folder(HYPERION.into())
            && went.1.contains(&HYPERION.to_owned()),
        format!("{found:?} {hyper:?} {went:?}"),
    );

    // The view is pane state.
    let saved = cx.update(|cx| {
        let ws = run.workspace.read(cx);
        ws.ordered_panes().into_iter().find_map(|id| {
            ws.pane(&id).filter(|p| p.kind == "ebooks").and_then(|p| p.state.get("booksView").and_then(|v| v.as_str()).map(str::to_owned))
        })
    });
    check.ok("the folder shown is saved with the pane", saved.as_deref() == Some(&format!("/{HYPERION}")[..]), format!("{saved:?}"));

    // Narrow: the sidebar is hidden, and its button shows it over the shelf.
    crate::capture::mac::set_content_size(run.ns(), 600., 900.);
    let hidden = until(run, cx, 3000, |books| !books.rail_drawn()).await;
    act(run, cx, |books, _, cx| books.toggle_rail(cx));
    run.frames(500, cx).await;
    run.shot("library-narrow");
    let shown = read(run, cx, |books| books.rail_over()).unwrap_or(false);
    check.ok(
        "a narrow pane hides the sidebar, and its button shows it over the shelf",
        hidden && shown,
        format!("hidden {hidden}, shown {shown}"),
    );
    crate::capture::mac::set_content_size(run.ns(), 1600., 1000.);
    run.frames(300, cx).await;
}
