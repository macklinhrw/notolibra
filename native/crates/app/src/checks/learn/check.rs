//! The Learn applet's off-screen check (`NOTOLIBRA_CAPTURE=<dir/native.png>
//! NOTOLIBRA_LEARN_TEST=1`): a hidden window and a scratch vault
//! (`/tmp/notolibra-learn-test-<pid>/Vault`).
//!
//! It opens Learn from a launcher tab and checks: Today with no lessons; a
//! lesson made from a goal typed with real keys (its folder and note made
//! only then); skill and memory atoms added, each requiring the one
//! selected, in the lesson's sequence; an atom's note edited on disk
//! showing in the graph without a reload; every new atom queued, nothing
//! locked behind its prerequisites; a review rated with the keyboard,
//! written into the atom's properties and the review log; "I already know this"; a
//! memory revealed with Space and rated Again. Pictures:
//! `native-learn-window-<state>.png`.

use crate::capture::mac;
use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use crate::learn::pane::Page;
use crate::workspace::PaneWorkspace;
use gpui_kit::*;
use learn::atom::Kind;
use std::path::{Path, PathBuf};

pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("notolibra-learn-test-{}", std::process::id()))
}

pub fn scratch_vault() -> PathBuf {
    let dir = scratch_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let vault = dir.join("Vault");
    let _ = std::fs::create_dir_all(&vault);
    let _ = std::fs::write(vault.join("Welcome.md"), "# Welcome\n\nNotes.\n");
    vault
}

fn look<R>(view: &Entity<LearnPane>, cx: &mut AsyncApp, f: impl FnOnce(&LearnPane, &App) -> R) -> R {
    cx.update(|cx| f(view.read(cx), cx))
}

fn with<R>(
    d: &Driver,
    view: &Entity<LearnPane>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut LearnPane, &mut Window, &mut Context<LearnPane>) -> R,
) -> Option<R> {
    let view = view.clone();
    d.with_window(cx, |window, cx| view.update(cx, |pane, cx| f(pane, window, cx)))
}

/// Waits for a scan after `after` scans.
async fn scanned(d: &Driver, view: &Entity<LearnPane>, after: u64, cx: &mut AsyncApp) -> bool {
    d.until(5000, cx, |cx| look(view, cx, |p, _| p.scans > after)).await.is_some()
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn read(vault: &Path, path: &str) -> String {
    std::fs::read_to_string(vault.join(path)).unwrap_or_default()
}

/// A lesson's review log, every month's file and the single one from
/// before them, oldest first.
fn review_log(vault: &Path, folder: &str) -> String {
    let mut months: Vec<String> = std::fs::read_dir(vault.join(folder))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(learn::log::month_of))
        .collect();
    months.sort();
    let mut out = read(vault, &format!("{folder}/{}", learn::log::FILE));
    for month in months {
        out.push_str(&read(vault, &format!("{folder}/{}", learn::log::month_file(&month))));
    }
    out
}

pub async fn run(workspace: Entity<PaneWorkspace>, window: AnyWindowHandle, path: &Path, cx: &mut AsyncApp) {
    // Lessons start tutors: they run on the fake Codex and fake Claude in a
    // scratch chat store, so a check never calls a model or touches real chats.
    let (Some(codex), Some(claude)) = (crate::checks::chat::check::fake_codex(), crate::checks::chat::check::fake_claude()) else {
        log::error!("learn: FAIL no fake-codex or fake-claude (build them with `cargo build -p chat_runtime --bins`)");
        return;
    };
    let claude_log = scratch_dir().join("claude.jsonl");
    let _ = std::fs::remove_file(&claude_log);
    // SAFETY: set before the chat runtime starts; nothing reads them concurrently.
    unsafe {
        std::env::set_var("NOTOLIBRA_CHAT_STORE", scratch_dir().join("chats"));
        std::env::set_var("NOTOLIBRA_CODEX_PATH", &codex);
        std::env::set_var("FAKE_CODEX_LOG", scratch_dir().join("codex.jsonl"));
        std::env::set_var("NOTOLIBRA_CLAUDE_PATH", &claude);
        std::env::set_var("FAKE_CLAUDE_LOG", &claude_log);
        std::env::set_var("FAKE_CLAUDE_HOME", scratch_dir().join("claude-sessions"));
    }
    let Some(mut d) = Driver::new("learn", workspace, window, path, cx) else {
        log::error!("learn: no window");
        return;
    };
    let vault = d.read(cx, |ws, _| ws.vault().to_owned());
    d.frames(500, cx).await;
    d.act(cx, |ws, window, cx| {
        ws.open_launcher_tab(None, window, cx);
    });
    d.frames(200, cx).await;
    d.type_text("learn");
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    let opened = d.until(3000, cx, |cx| d.active(cx).1 == "learn").await.is_some();
    let (id, kind, _) = d.active(cx);
    d.ok("the launcher's Learn applet opens in its tab", opened && kind == "learn", &kind);
    let Some(view) =
        d.until(3000, cx, |cx| d.read(cx, |ws, _| ws.learn_view(&id)).is_some()).await.and_then(|_| d.read(cx, |ws, _| ws.learn_view(&id)))
    else {
        d.summary();
        return;
    };
    let loaded = d.until(5000, cx, |cx| look(&view, cx, |p, _| p.scans > 0)).await.is_some();
    let (page, titles, _, _) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok(
        "an empty vault opens on Today, with no lessons",
        loaded && page == Page::Today && titles.is_empty(),
        format!("{page:?} {titles:?}"),
    );
    d.shot("empty", None, cx).await;
    // The Japanese pack (`check_japanese`), installed before any chat starts, as at app start.
    crate::checks::learn::check_japanese::install_pack();
    // Lessons shaped like courses (`check_course_ui`); alone with NOTOLIBRA_LEARN_ONLY=course.
    // Learn by keyboard in Vim mode (`check_vim`); alone with NOTOLIBRA_LEARN_ONLY=vim.
    if crate::checks::learn::check_vim::only() {
        crate::checks::learn::check_vim::run(&mut d, &view, &vault, cx).await;
        d.summary();
        return;
    }
    if crate::checks::learn::check_course_ui::only() {
        crate::checks::learn::check_course_ui::run(&mut d, &view, &vault, cx).await;
        d.summary();
        return;
    }
    // Format version 4's 3D alone (`explainer/checks.rs`, `sampler_3d` and `tensor_block`) with NOTOLIBRA_LEARN_ONLY=3d; the block alone with =3d-block.
    if std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "3d-block") {
        crate::checks::learn::explainer::checks::tensor_block(&mut d, &view, &vault, "Learning/Space/Content", cx).await;
        d.summary();
        return;
    }
    if std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "3d") {
        crate::checks::learn::explainer::checks::sampler_3d(&mut d, &view, &vault, "Learning/Space/Content", cx).await;
        crate::checks::learn::explainer::checks::tensor_block(&mut d, &view, &vault, "Learning/Space/Content", cx).await;
        d.summary();
        return;
    }
    // Format version 4's motion, layout and kits alone (`explainer/checks.rs`, `sampler_motion` and `sampler_kits`) with NOTOLIBRA_LEARN_ONLY=motion.
    if std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "motion") {
        crate::checks::learn::explainer::checks::sampler_motion(&mut d, &view, &vault, "Learning/Motion/Content", cx).await;
        crate::checks::learn::explainer::checks::sampler_kits(&mut d, &view, &vault, "Learning/Motion/Content", cx).await;
        d.summary();
        return;
    }
    // The visual library as agents use it (`explainer/visuals.rs`): the charts gallery with NOTOLIBRA_LEARN_ONLY=charts, the
    // layout advice and film strips with =lints, the reference's examples with =reference, the three with =visuals.
    if std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "preview") {
        crate::checks::learn::explainer::visuals::preview_folder(&mut d, &vault, cx).await;
        d.summary();
        return;
    }
    if let Ok(only) = std::env::var("NOTOLIBRA_LEARN_ONLY")
        && ["charts", "lints", "reference", "visuals", "case"].contains(&only.as_str())
    {
        use crate::checks::learn::explainer::visuals;
        if only == "case" || only == "visuals" {
            visuals::first_use(&mut d, &view, &vault, "Learning/Visuals/Content", cx).await;
        }
        if only == "charts" || only == "visuals" {
            visuals::gallery(&mut d, &view, &vault, "Learning/Visuals/Content", cx).await;
        }
        if only == "lints" || only == "visuals" {
            visuals::lints(&mut d, &vault, "Learning/Visuals/Content", cx).await;
        }
        if only == "reference" || only == "visuals" {
            visuals::reference(&mut d, &vault, cx).await;
        }
        d.summary();
        return;
    }
    // Card audio (`check_audio`); alone with NOTOLIBRA_LEARN_ONLY=audio.
    if crate::checks::learn::check_audio::only() {
        crate::checks::learn::check_audio::run(&mut d, &view, &vault, cx).await;
        d.summary();
        return;
    }

    // A lesson from a goal typed with real keys; nothing on disk before Start.
    with(&d, &view, cx, |p, window, cx| p.start_new_lesson(window, cx));
    d.frames(200, cx).await;
    d.type_text("I want to learn calculus starting from limits");
    d.frames(200, cx).await;
    let typed = look(&view, cx, |p, cx| p.draft.as_ref().map(|d| d.goal.read(cx).value().to_string()));
    d.ok("the goal field takes typing", typed.as_deref() == Some("I want to learn calculus starting from limits"), format!("{typed:?}"));
    d.ok("no lesson is made before it starts", !vault.join("Learning").exists(), "Learning exists");
    // Any time a day and length: half an hour for 6 weeks.
    with(&d, &view, cx, |p, window, cx| {
        p.set_day_unit(1, cx);
        if let Some(draft) = &p.draft {
            draft.daily.update(cx, |input, cx| input.set_text("0.5", window, cx));
            draft.length.update(cx, |input, cx| input.set_text("6", window, cx));
        }
    });
    d.frames(100, cx).await;
    let pace = look(&view, cx, |p, cx| p.draft_pace(cx));
    let six_weeks = chrono::Local::now().date_naive() + chrono::Duration::days(42);
    d.ok("the pace takes any number and a length", pace == Some((Ok(Some(30)), Ok(Some(six_weeks)))), format!("{pace:?}"));
    d.shot("new-lesson", None, cx).await;
    let scans = look(&view, cx, |p, _| p.scans);
    with(&d, &view, cx, |p, _, cx| p.create_lesson(cx));
    scanned(&d, &view, scans, cx).await;
    let title = "Calculus starting from limits";
    let lesson_path = format!("Learning/{title}/{title}.md");
    let note = read(&vault, &lesson_path);
    let (page, titles, _, _) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok(
        "Start lesson makes its folder and note from the goal",
        note.contains("type: lesson")
            && note.contains("goal: \"I want to learn calculus starting from limits\"")
            && note.contains("new_per_day: 10")
            && note.contains("minutes_per_day: 30")
            && note.contains(&format!("finish_by: {}", six_weeks.format("%Y-%m-%d"))),
        &note,
    );
    d.ok(
        "the new lesson is listed and shown",
        titles == [title] && page == Page::Lesson(lesson_path.clone()),
        format!("{page:?} {titles:?}"),
    );
    let (list, _, _) = look(&view, cx, |p, _| p.chrome_for_test());
    d.ok("an open lesson puts the lesson list away", !list, list);
    // A new lesson opens its tutor's popup; closed, the graph is the learner's.
    let (open, _) = look(&view, cx, |p, _| p.tutor_for_test());
    with(&d, &view, cx, |p, _, cx| p.toggle_tutor(cx));
    d.ok("a new lesson opens its tutor popup", open, open);
    // Its dashboard, before the tutor has made anything.
    with(&d, &view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    d.frames(150, cx).await;
    let empty = look(&view, cx, |p, _| p.course_for_test());
    d.ok(
        "a new lesson's course page has no explainers or skills yet",
        empty.as_ref().is_some_and(|r| r.rows.is_empty() && r.current.is_none() && r.memories_today == 0),
        format!("{empty:?}"),
    );
    d.shot("course-page-empty", None, cx).await;
    with(&d, &view, cx, |p, _, cx| p.show_lesson(&lesson_path, cx));
    d.frames(60, cx).await;

    // Atoms, written to disk as the lesson's agent writes them (the applet has no
    // buttons to make them): a chain of two skills and a memory, in the sequence.
    let mut atoms = Vec::new();
    let names = ["New skill", "New skill 2", "New memory"].map(str::to_owned).to_vec();
    for (i, (kind, name)) in [Kind::Skill, Kind::Skill, Kind::Memory].into_iter().zip(&names).enumerate() {
        let requires: Vec<String> = if i == 0 { Vec::new() } else { vec![names[i - 1].clone()] };
        let path = format!("{}/{name}.md", learn::atoms_folder(&format!("Learning/{title}"), kind.folder()));
        let _ = std::fs::create_dir_all(vault.join(&path).parent().unwrap_or(&vault));
        let _ = std::fs::write(vault.join(&path), learn::atom::new_note(kind, name, title, &requires, None));
        atoms.push(path);
    }
    let sequence = names.iter().map(|n| format!("[[{n}]]")).collect();
    let lesson_text =
        learn::props::set(&read(&vault, &lesson_path), &[("sequence", note_model::frontmatter::PropertyValue::List(sequence))])
            .unwrap_or_default();
    let scans = look(&view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(&lesson_path), lesson_text);
    crate::index::of(&vault).touched(atoms.iter().cloned().chain([lesson_path.clone()]));
    scanned(&d, &view, scans, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let read_back: Vec<String> = data.atoms.iter().map(|a| a.path.clone()).collect();
    d.ok(
        "atoms written to Atoms/Skills and Atoms/Memory are read into the lesson",
        atoms.iter().all(|a| read_back.contains(a)),
        format!("{read_back:?}"),
    );
    let second = data.atom_named("New skill 2").map(|i| data.atoms[i].requires.clone());
    d.ok("an atom's requirements are read", second.as_deref() == Some(&["New skill".to_owned()][..]), format!("{second:?}"));
    d.ok("the lesson's sequence lists them in order", data.lesson.sequence == names, format!("{:?}", data.lesson.sequence));

    // Editing an atom's note shows in the graph without a reload.
    let memory = &atoms[2];
    let text = read(&vault, memory)
        .replace("## Question\n\n\n\n", "## Question\n\nWhat is the derivative of x²?\n\n")
        .replace("## Answer\n\n", "## Answer\n\n2x\n");
    let scans = look(&view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(memory), &text);
    crate::index::of(&vault).touched([memory.clone()]);
    scanned(&d, &view, scans, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let question = data.atom_named("New memory").map(|i| data.atoms[i].question.clone());
    let layout = learn::graph::layout(&data.atoms, &data.lesson.sequence);
    d.ok(
        "an atom's note edited on disk is read again",
        question.as_deref() == Some("What is the derivative of x²?"),
        format!("{question:?}"),
    );
    d.ok(
        "the graph lays the chain out in three columns",
        layout.columns == 3 && layout.edges.len() == 2,
        format!("{} columns, {} edges", layout.columns, layout.edges.len()),
    );
    let (_, _, queue, _) = look(&view, cx, |p, _| p.shown_for_test());
    // Both skills are offered (nothing locked); the memory waits for its skill to be begun.
    let memory_queued = library
        .queue(&look(&view, cx, |p, _| p.scheduler.clone()), chrono::Utc::now(), None)
        .iter()
        .any(|q| matches!(q.item, learn::library::Item::Memory(_)));
    d.ok(
        "every new skill is queued, nothing locked behind its prerequisites; a new memory waits for its skill",
        queue == 2 && !memory_queued,
        format!("{queue} queued, memory {memory_queued}"),
    );

    // The graph: circles laid out by physics, clicked and dragged with the mouse.
    let graph = look(&view, cx, |p, _| p.graph.clone());
    let settled = d.until(4000, cx, |cx| cx.update(|cx| !graph.read(cx).nodes_for_test().1)).await.is_some();
    let (nodes, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
    d.ok("the graph draws each atom as a node, and its physics settles", settled && nodes.len() == 3, format!("{nodes:?}"));
    let apart = nodes.iter().enumerate().all(|(i, a)| nodes.iter().skip(i + 1).all(|b| (a.2 - b.2).hypot(a.3 - b.3) > 20.));
    d.ok("no two nodes overlap", apart, format!("{nodes:?}"));
    if let Some((_, _, x, y)) = nodes.iter().find(|n| n.0 == "New skill 2").cloned() {
        mac::send_mouse(d.ns(), mac::MouseKind::Down, f64::from(x), f64::from(y));
        mac::send_mouse(d.ns(), mac::MouseKind::Up, f64::from(x), f64::from(y));
        d.frames(120, cx).await;
        let picked = look(&view, cx, |p, _| p.selected.clone());
        d.ok("a click on a node selects it", picked.as_deref() == Some(atoms[1].as_str()), format!("{picked:?}"));
        // Its card opens beside it.
        d.frames(100, cx).await;
        let placed = look(&view, cx, |p, cx| Some((p.card_at_for_test()?, p.graph.read(cx).place_of(&atoms[1])?)));
        let beside = placed.is_some_and(|((left, top), (x, y, r, _))| {
            // Just beside its circle (the card's 12 px gap, its 380 px width, its 320 px height guess).
            let right_of = (left - (x + r + 12.)).abs() < 1. && top <= y + 30. && y <= top + 400.;
            let left_of = (left + 380. - (x - r - 12.)).abs() < 1. && top <= y + 30. && y <= top + 400.;
            // A narrow page: above or below it, over its column (its bottom edge just above it).
            let over = left <= x && x <= left + 380. && (((top + 320.) - (y - r - 12.)).abs() < 1. || (top - (y + r + 12.)).abs() < 1.);
            right_of || left_of || over
        });
        d.ok("the clicked node's card opens beside it", beside, format!("{placed:?}"));
        // A drag moves it.
        mac::send_mouse(d.ns(), mac::MouseKind::Down, f64::from(x), f64::from(y));
        for step in 1..=6 {
            mac::send_mouse(d.ns(), mac::MouseKind::Dragged, f64::from(x) + f64::from(step) * 10., f64::from(y) + f64::from(step) * 6.);
            d.frames(20, cx).await;
        }
        let (during, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
        mac::send_mouse(d.ns(), mac::MouseKind::Up, f64::from(x) + 60., f64::from(y) + 36.);
        let moved =
            during.iter().find(|n| n.0 == "New skill 2").is_some_and(|n| (n.2 - (x + 60.)).abs() < 6. && (n.3 - (y + 36.)).abs() < 6.);
        let card = look(&view, cx, |p, _| p.card_at_for_test());
        d.ok("dragging a node moves it under the pointer", moved, format!("{during:?}, from ({x}, {y}), card at {card:?}"));
        d.frames(150, cx).await;
    }

    // Skills aren't flashcards: Review offers only the memory (nothing is
    // locked behind its prerequisites, so it's there from the start).
    with(&d, &view, cx, |p, window, cx| p.start_review(None, window, cx));
    d.frames(100, cx).await;
    let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok("a skill is never reviewed as a flashcard", review.as_ref().is_none_or(|r| r.0 == "New memory"), format!("{review:?}"));
    with(&d, &view, cx, |p, _, cx| p.end_session(cx));
    d.frames(60, cx).await;

    // Its explainer opens in the app's browser.
    let scans = look(&view, cx, |p, _| p.scans);
    let _ = std::fs::create_dir_all(vault.join(format!("Learning/{title}/Content")));
    // In the explainer format, with a wiki link to the lesson's note and the quiz link.
    let page = format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>New skill</title>\n<script src=\"explainer.js\"></script>\n<header><h1>New skill</h1></header>\n<section id=\"one\"><h2>One</h2><p>Part of [[{title}|the lesson]].</p>\n<quiz-link>Take the quiz</quiz-link></section>\n"
    );
    let _ = std::fs::write(vault.join(format!("Learning/{title}/Content/New skill.html")), page);
    crate::index::of(&vault).touched([format!("Learning/{title}/Content/New skill.html")]);
    scanned(&d, &view, scans, cx).await;
    let runtime =
        std::fs::read_to_string(vault.join(format!("Learning/{title}/Content/{}", learn::explainer::RUNTIME_FILE))).unwrap_or_default();
    d.ok(
        "the lesson's Content folder holds the explainer format's runtime, as built into the app",
        runtime == learn::explainer::RUNTIME,
        runtime.len(),
    );
    // Read explainer: a page in the format is drawn in Learn, not in a browser tab.
    with(&d, &view, cx, |p, _, cx| p.open_explainer(&atoms[0], cx));
    let native = d.until(5000, cx, |cx| look(&view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.drawn.0 > 0))).await.is_some();
    let report = look(&view, cx, |p, _| p.explainer_for_test());
    let (page_shown, _, _, _) = look(&view, cx, |p, _| p.shown_for_test());
    let explainer_path = format!("Learning/{title}/Content/New skill.html");
    d.ok(
        "Read explainer on a page in the format draws it in Learn (full-pane, its section drawn), not in a browser tab",
        native
            && d.active(cx).1 == "learn"
            && page_shown == Page::Explainer(explainer_path.clone())
            && report.as_ref().is_some_and(|r| r.sections == 1 && r.drawn.0 == 1)
            && !look(&view, cx, |p, _| p.chrome_for_test().0),
        format!("{:?} {page_shown:?} {report:?}", d.active(cx)),
    );
    d.shot("explainer", None, cx).await;
    // Its links: a wiki link to the lesson opens the lesson in Learn; its quiz link the skill.
    with(&d, &view, cx, |p, _, cx| p.explainer_link(&crate::learn::explainer::page::LinkAction::Open(title.to_owned()), cx));
    let lesson_note = format!("Learning/{title}/{title}.md");
    let linked = d.until(5000, cx, |cx| look(&view, cx, |p, _| p.page == Page::Lesson(lesson_note.clone()))).await.is_some();
    d.ok(
        "a wiki link in an explainer drawn in Learn opens the lesson in Learn",
        linked,
        format!("{:?}", look(&view, cx, |p, _| p.page.clone())),
    );
    with(&d, &view, cx, |p, _, cx| p.open_explainer(&atoms[0], cx));
    d.until(5000, cx, |cx| look(&view, cx, |p, _| p.explainer_for_test().is_some())).await;
    with(&d, &view, cx, |p, window, cx| p.explainer_quiz(None, window, cx));
    let quizzed =
        d.until(3000, cx, |cx| look(&view, cx, |p, _| p.notice_for_test()).is_some_and(|n| n.contains("New skill"))).await.is_some();
    d.ok(
        "its quiz link opens the skill the file is named for in Learn",
        quizzed,
        format!("{:?}", look(&view, cx, |p, _| p.notice_for_test())),
    );
    // Open in browser: the same file in the app's browser, whose links still reach the app.
    with(&d, &view, cx, |p, _, cx| p.open_explainer(&atoms[0], cx));
    d.until(5000, cx, |cx| look(&view, cx, |p, _| p.explainer_for_test().is_some())).await;
    with(&d, &view, cx, |p, _, cx| p.open_explainer_in_browser(cx));
    let browsed = d.until(3000, cx, |cx| d.active(cx).1 == "browser").await.is_some();
    d.ok("Open in browser shows the explainer in a browser tab", browsed, d.active(cx).1);
    // Its links reach into the app: a wiki link opens the note, the quiz link Learn.
    let browser_tab = d.active(cx).0;
    // Clicks `selector` once the page is built, and says so; tried until it does
    // (a script sent before the page loads goes with the old document).
    async fn click(d: &Driver, tab: &str, selector: &str, cx: &mut AsyncApp) -> bool {
        let script = format!(
            "(function go(n) {{ const a = document.documentElement.dataset.explainer && document.querySelector('{selector}'); if (a) {{ a.click(); console.log('\\u0001notolibra-test clicked {selector}'); }} else if (n < 40) setTimeout(() => go(n + 1), 25); }})(0)"
        );
        for _ in 0..20 {
            let state = d.act(cx, |ws, _, cx| {
                let browser = ws.browser_for_test(tab)?;
                browser.read(cx).run_script(&script);
                Some(browser.read(cx).page_state())
            });
            let Some(Some(state)) = state else { return false };
            for _ in 0..12 {
                d.frames(2, cx).await;
                if state.lock().unwrap().test_reports.iter().any(|r| r.contains(selector)) {
                    return true;
                }
            }
        }
        false
    }
    click(&d, &browser_tab, "a.wiki", cx).await;
    // The link is to the lesson's note: a lesson opens in Learn, on its page.
    let on_lesson = |cx: &mut AsyncApp| {
        d.read(cx, |ws, cx| {
            ws.learn_view(&ws.active_pane().unwrap_or_default())
                .is_some_and(|v| matches!(&v.read(cx).page, Page::Lesson(p) if *p == lesson_note))
        })
    };
    let linked = d.until(5000, cx, |cx| d.active(cx).1 == "learn" && on_lesson(cx)).await.is_some();
    d.ok("an explainer's wiki link to a lesson opens the lesson in Learn, not its Markdown", linked, format!("{:?}", d.active(cx)));
    d.act(cx, |ws, window, cx| ws.activate(&browser_tab, true, window, cx));
    d.frames(30, cx).await;
    click(&d, &browser_tab, "quiz-link a", cx).await;
    let quizzed = d
        .until(5000, cx, |cx| {
            d.active(cx).1 == "learn" && look(&view, cx, |p, _| p.notice_for_test()).is_some_and(|n| n.contains("New skill"))
        })
        .await
        .is_some();
    d.ok(
        "its quiz link opens Learn on the skill (no quiz is waiting yet, and it says so)",
        quizzed,
        format!("{:?} {:?}", d.active(cx), look(&view, cx, |p, _| p.notice_for_test())),
    );
    d.act(cx, |ws, window, cx| ws.activate(&id, true, window, cx));
    d.frames(100, cx).await;
    // Agents' view: the page drawn by Learn out of sight, for the explainer agent and reviewers.
    crate::checks::learn::explainer::checks::agent_view_page(&mut d, &vault, &title, cx).await;
    // The format's controls and components, and selecting text (explainer/checks.rs).
    crate::checks::learn::explainer::checks::sampler(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    // Format version 4's sampler: paints, clips, pictures, labels, markers, and the pointer's events.
    crate::checks::learn::explainer::checks::sampler_v4(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    // Format version 4's 3D: scenes drawn by the `scene3d` crate, turned, zoomed, recoloured and pictured for agents.
    crate::checks::learn::explainer::checks::sampler_3d(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    crate::checks::learn::explainer::checks::tensor_block(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    // Format version 4's motion and layout (tweens, a scrubbed timeline, keyed shapes, views, a wide figure, a grid), then its kits.
    crate::checks::learn::explainer::checks::sampler_motion(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    crate::checks::learn::explainer::checks::sampler_kits(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    // The visual library as agents use it: the charts gallery in the app, the layout advice and film strips, the reference's examples.
    crate::checks::learn::explainer::visuals::gallery(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    crate::checks::learn::explainer::visuals::lints(&mut d, &vault, &format!("Learning/{title}/Content"), cx).await;
    crate::checks::learn::explainer::visuals::reference(&mut d, &vault, cx).await;
    crate::checks::learn::explainer::visuals::first_use(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;
    // Reading it as a book: the outline, the foot, the settings, the place kept.
    crate::checks::learn::explainer::checks::reading(&mut d, &view, &vault, &format!("Learning/{title}/Content"), cx).await;

    // A quiz, written as the lesson's agent will write one.
    let quiz = format!("Learning/{title}/Atoms/Quizzes/Quiz New skill.md");
    let _ = std::fs::create_dir_all(vault.join(format!("Learning/{title}/Atoms/Quizzes")));
    let questions = "## Question 1\n\n- type: multiple-choice\n- objective: [[New skill]]\n- bloom: apply\n- difficulty: 2\n\nWhat is $2 + 2$?\n\n- [ ] 3\n- [x] 4\n- [ ] 5\n\n### Explanation\n\nTwo and two make four.\n\n## Question 2\n\n- type: multiple-choice\n- objective: [[New skill]]\n- difficulty: 2\n\nWhat is $3 \\times 3$?\n\n- [x] 9\n- [ ] 6\n\n### Explanation\n\nThree threes.\n\n## Question 3\n\n- type: multiple-choice\n- objective: [[New skill]]\n- difficulty: 4\n\nWhich is prime?\n\n- [ ] 9\n- [ ] 15\n- [x] 13\n\n### Explanation\n\n13 has no divisors but 1 and itself.\n";
    let written = learn::test_atom::new_note(
        learn::test_atom::TestKind::Quiz,
        "Quiz New skill",
        title,
        &[("New skill".into(), None)],
        Some(questions),
    );
    let scans = look(&view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(&quiz), &written);
    crate::index::of(&vault).touched([quiz.clone()]);
    scanned(&d, &view, scans, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let parsed = data.test_named("Quiz New skill").map(|t| data.tests[t].questions.len());
    d.ok("the quiz's three questions are read", parsed == Some(3), format!("{parsed:?}"));
    let queued = library.queue(&look(&view, cx, |p, _| p.scheduler.clone()), chrono::Utc::now(), None);
    let as_skill = |name: &str| queued.iter().any(|q| matches!(q.item, learn::library::Item::Skill(i) if data.atoms[i].title == name));
    d.ok(
        "the new skill is queued as its quiz",
        queued.iter().any(|q| matches!(q.item, learn::library::Item::Test(_))) && !as_skill("New skill"),
        format!("{queued:?}"),
    );
    with(&d, &view, cx, |p, _, cx| p.select_atom(Some(quiz.clone()), cx));
    d.frames(100, cx).await;
    let kept = look(&view, cx, |p, _| p.selected.clone());
    d.ok("a selected test stays selected", kept.as_deref() == Some(quiz.as_str()), format!("{kept:?}"));
    d.shot("lesson", None, cx).await;

    // Taking it with the keyboard: a number chooses (and changes) the answer, the arrows
    // and Return move between questions, and Return on the last one finishes.
    with(&d, &view, cx, |p, window, cx| p.start_test(&quiz, window, cx));
    d.frames(200, cx).await;
    let run = look(&view, cx, |p, _| p.test_for_test());
    d.ok("Take test opens on its first question", run == Some(("Quiz New skill".into(), 0, None, false, false)), format!("{run:?}"));
    let started = d
        .until(3000, cx, |_| read(&vault, &quiz).contains("status: \"started\"") || read(&vault, &quiz).contains("status: started"))
        .await
        .is_some();
    d.ok("the test is marked started", started, read(&vault, &quiz));
    d.key(20, "3", 0);
    d.frames(60, cx).await;
    let first = d.until(3000, cx, |_| read(&vault, &quiz).contains("- chosen: 3\n- correct: no")).await.is_some();
    d.key(19, "2", 0);
    d.frames(60, cx).await;
    let changed = d.until(3000, cx, |_| read(&vault, &quiz).contains("- chosen: 2\n- correct: yes")).await.is_some();
    let note = read(&vault, &quiz);
    d.ok(
        "a chosen answer is written at once, and changing it replaces it",
        first && changed && note.matches("### Response").count() == 1,
        &note,
    );
    // Thoughts typed into their field.
    with(&d, &view, cx, |p, window, cx| {
        if let Some(run) = &p.test_run {
            let handle = run.answers[run.index].thoughts.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
    });
    d.frames(60, cx).await;
    d.type_text("two plus two is four");
    d.frames(60, cx).await;
    d.shot("test-question", None, cx).await;
    with(&d, &view, cx, |p, window, cx| p.focus(window, cx));
    d.key(124, "\u{F703}", 0);
    d.frames(150, cx).await;
    let run = look(&view, cx, |p, _| p.test_for_test());
    d.ok("Right goes to the next question", run.as_ref().is_some_and(|r| r.1 == 1 && r.2.is_none() && !r.3), format!("{run:?}"));
    let thought = d.until(3000, cx, |_| read(&vault, &quiz).contains("two plus two is four")).await.is_some();
    d.ok("leaving a question writes its thoughts with its answer", thought, read(&vault, &quiz));
    // The second wrong, then on to the last, which can't finish unanswered.
    d.key(19, "2", 0);
    d.key(36, "\r", 0);
    d.frames(150, cx).await;
    d.key(36, "\r", 0);
    d.frames(100, cx).await;
    let run = look(&view, cx, |p, _| p.test_for_test());
    d.ok(
        "the last question can't finish the test while it is unanswered",
        run.as_ref().is_some_and(|r| r.1 == 2 && !r.3),
        format!("{run:?}"),
    );
    d.shot("test-last", None, cx).await;
    // Back to the second: its answer is still chosen, and can be changed and changed back.
    d.key(123, "\u{F702}", 0);
    d.frames(150, cx).await;
    let run = look(&view, cx, |p, _| p.test_for_test());
    d.ok("Left goes back, the answer given still chosen", run.as_ref().is_some_and(|r| r.1 == 1 && r.2 == Some(1)), format!("{run:?}"));
    d.key(18, "1", 0);
    d.frames(60, cx).await;
    let right = d.until(3000, cx, |_| read(&vault, &quiz).matches("- correct: yes").count() == 2).await.is_some();
    d.key(19, "2", 0);
    d.frames(60, cx).await;
    let wrong = d.until(3000, cx, |_| read(&vault, &quiz).matches("- correct: yes").count() == 1).await.is_some();
    d.ok(
        "an earlier answer can be changed",
        right && wrong && read(&vault, &quiz).matches("### Response").count() == 2,
        read(&vault, &quiz),
    );
    d.key(124, "\u{F703}", 0);
    d.frames(100, cx).await;
    d.key(20, "3", 0);
    d.key(36, "\r", 0);
    d.frames(300, cx).await;
    let run = look(&view, cx, |p, _| p.test_for_test());
    d.ok("Return on the last question, answered, finishes the test", run.as_ref().is_some_and(|r| r.3 && r.4), format!("{run:?}"));
    d.shot("test-results", None, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let test = data.test_named("Quiz New skill").map(|t| data.tests[t].clone());
    // 2 + 4 of 8 by difficulty (the second wrong): 75%, Good.
    d.ok(
        "graded by difficulty: 75%",
        test.as_ref().is_some_and(|t| t.status == learn::test_atom::Status::Taken && t.score.is_some_and(|s| (s - 0.75).abs() < 1e-3)),
        format!("{:?}", test.as_ref().map(|t| (t.status, t.score))),
    );
    let skill = data.atom_named("New skill").map(|i| data.atoms[i].memory);
    d.ok("the skill gets one FSRS review from the quiz", skill.is_some_and(|m| m.reps == 1 && m.due.is_some()), format!("{skill:?}"));
    let closed = d
        .until(3000, cx, |_| read(&vault, &quiz).contains("status: \"taken\"") || read(&vault, &quiz).contains("status: taken"))
        .await
        .is_some();
    let log = review_log(&vault, &format!("Learning/{title}"));
    d.ok(
        "the test is closed and the log names it",
        closed && log.contains("[[New skill]] · Good · first review · [[Quiz New skill]] 2/3"),
        &log,
    );
    // Reviewing: Left from the results shows the last question, its answer fixed.
    d.key(123, "\u{F702}", 0);
    d.frames(150, cx).await;
    d.key(18, "1", 0);
    d.frames(60, cx).await;
    let run = look(&view, cx, |p, _| p.test_for_test());
    d.ok(
        "after finishing, questions show for review and answers can't change",
        run.as_ref().is_some_and(|r| r.1 == 2 && r.2 == Some(2) && r.3 && !r.4),
        format!("{run:?}"),
    );
    d.shot("test-review", None, cx).await;
    d.key(36, "\r", 0);
    d.frames(100, cx).await;
    d.key(36, "\r", 0);
    d.frames(100, cx).await;
    let (page, _, _, _) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok("leaving the results goes back to the lesson", page == Page::Lesson(lesson_path.clone()), format!("{page:?}"));
    with(&d, &view, cx, |p, window, cx| p.start_test(&quiz, window, cx));
    d.frames(60, cx).await;
    let again = look(&view, cx, |p, _| p.test_for_test());
    d.ok("a taken test opens on its results, not to be taken again", again.as_ref().is_some_and(|r| r.3 && r.4), format!("{again:?}"));
    with(&d, &view, cx, |p, _, cx| p.end_test(cx));
    d.frames(60, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let queued = library.queue(&look(&view, cx, |p, _| p.scheduler.clone()), chrono::Utc::now(), None);
    let data = &library.lessons[0];
    let next = queued.iter().find_map(|q| match q.item {
        learn::library::Item::Skill(i) => Some(data.atoms[i].title.clone()),
        _ => None,
    });
    // Three multiple-choice answers, two right, can't show the skill (docs/learn-course-design.md,
    // section 3): its measure has evidence, its low end is under the pass bar and its high end
    // under the mastery bar (so it reads neither passed nor "needs more evidence"), it isn't
    // decided "not yet" on one wrong answer, and what builds on it is offered anyway. Its shown
    // mastery is the estimate times how well it has held.
    let scheduler = look(&view, cx, |p, _| p.scheduler.clone());
    let proof = data.atom_named("New skill").map(|i| {
        let m = data.measure(i).into_owned();
        let shown = data.mastery(&scheduler, i, chrono::Utc::now());
        (
            m.clone(),
            data.needs_more_evidence(i),
            data.is_passed(&scheduler, i, chrono::Utc::now()),
            (shown - m.estimate * data.held(i)).abs() < 1e-4,
        )
    });
    d.ok(
        "a quiz of three leaves the skill unproven, and what builds on it is still offered",
        next.as_deref() == Some("New skill 2")
            && proof.as_ref().is_some_and(|(m, needed, passed, shown)| {
                m.has_evidence()
                    && m.low < learn::measure::PASS_BAR
                    && m.high < data.lesson.mastery_threshold
                    && !m.not_yet()
                    && !needed
                    && !passed
                    && *shown
            }),
        format!("{next:?} {proof:?}"),
    );

    // A diagnostic's miss: it counts like any test (November 2, 2026): a review and evidence.
    let diagnostic = format!("Learning/{title}/Atoms/Quizzes/Diagnostic {title}.md");
    let question = "## Question 1\n\n- type: multiple-choice\n- objective: [[New skill 2]]\n- difficulty: 3\n\nWhat is $5 - 2$?\n\n- [ ] 2\n- [x] 3\n\n### Explanation\n\nFive less two.\n";
    let scans = look(&view, cx, |p, _| p.scans);
    let _ = std::fs::write(
        vault.join(&diagnostic),
        learn::test_atom::new_note(
            learn::test_atom::TestKind::Diagnostic,
            &format!("Diagnostic {title}"),
            title,
            &[("New skill 2".into(), None)],
            Some(question),
        ),
    );
    crate::index::of(&vault).touched([diagnostic.clone()]);
    scanned(&d, &view, scans, cx).await;
    with(&d, &view, cx, |p, window, cx| p.start_test(&diagnostic, window, cx));
    d.frames(150, cx).await;
    d.key(18, "1", 0);
    d.frames(60, cx).await;
    d.key(36, "\r", 0);
    let logged = d
        .until(3000, cx, |_| {
            review_log(&vault, &format!("Learning/{title}")).contains("[[New skill 2]] · Again · first review · [[Diagnostic")
        })
        .await
        .is_some();
    d.frames(100, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let missed = data.atom_named("New skill 2").map(|i| {
        (
            data.atoms[i].memory.is_new(),
            data.measure(i).has_evidence(),
            data.is_passed(&look(&view, cx, |p, _| p.scheduler.clone()), i, chrono::Utc::now()),
        )
    });
    d.ok(
        "a skill missed in the diagnostic is reviewed, its miss counted as evidence",
        logged && missed == Some((false, true, false)),
        format!("{missed:?}"),
    );
    d.shot("diagnostic-results", None, cx).await;
    with(&d, &view, cx, |p, _, cx| p.end_test(cx));
    d.frames(60, cx).await;

    // I already know this, then a memory revealed with Space and rated Again.
    with(&d, &view, cx, |p, _, cx| p.mark_known(&atoms[1], cx));
    d.frames(100, cx).await;
    with(&d, &view, cx, |p, window, cx| p.start_review(None, window, cx));
    d.frames(150, cx).await;
    let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok("the memory built on a known skill comes up", review == Some(("New memory".to_owned(), false)), format!("{review:?}"));
    d.key(18, "1", 0);
    d.frames(100, cx).await;
    let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok("a memory can't be rated before its answer shows", review == Some(("New memory".to_owned(), false)), format!("{review:?}"));
    d.key(49, " ", 0);
    d.frames(150, cx).await;
    let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok("Space shows the answer", review == Some(("New memory".to_owned(), true)), format!("{review:?}"));
    d.shot("review-memory", None, cx).await;
    d.key(18, "1", 0);
    d.frames(300, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let memory = data.atom_named("New memory").map(|i| data.atoms[i].memory);
    let soon = memory.and_then(|m| m.due).is_some_and(|due| due - chrono::Utc::now() < chrono::Duration::hours(12));
    d.ok("Again brings a memory back the same day", memory.is_some_and(|m| m.reps == 1) && soon, format!("{memory:?}"));
    // The review picks each memory when it's due: the miss isn't shown early; the review waits for it.
    let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
    let waiting = look(&view, cx, |p, _| p.session.as_ref().and_then(|s| s.waiting));
    let due = memory.and_then(|m| m.due);
    // The atom's note keeps the due time to the second; the session has it to the millisecond.
    let same_second = waiting.zip(due).is_some_and(|(w, d)| w.timestamp() == d.timestamp());
    d.ok(
        "a missed memory isn't shown before it's due; the review waits for it",
        review.is_none() && same_second,
        format!("{review:?}, waiting {waiting:?}, due {due:?}"),
    );
    d.shot("review-waiting", None, cx).await;
    let log = review_log(&vault, &format!("Learning/{title}"));
    d.ok("the log has every review, three of them first reviews", log.matches("first review").count() == 3, &log);
    d.key(53, "\u{1b}", 0);
    d.frames(100, cx).await;
    dashboard(&mut d, &view, &vault, &lesson_path, title, cx).await;
    with(&d, &view, cx, |p, _, cx| p.show_today(cx));
    d.shot("today", None, cx).await;
    // Wide: the list docks and the atom sits beside the graph.
    with(&d, &view, cx, |p, _, cx| {
        p.show_lesson(&lesson_path, cx);
        p.select_atom(Some(atoms[2].clone()), cx);
    });
    d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    d.frames(300, cx).await;
    let width = look(&view, cx, |p, _| p.width.get());
    d.ok("a maximized Learn pane docks its list", width >= crate::learn::pane::DOCK_WIDTH, width);
    d.shot("lesson-wide", None, cx).await;
    with(&d, &view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
    d.frames(150, cx).await;
    d.shot("dashboard-wide", None, cx).await;
    with(&d, &view, cx, |p, _, cx| p.show_today(cx));
    d.shot("today-wide", None, cx).await;

    // A deck: many cards in one note (docs/learn-language-courses.md, section 1), each
    // review of a card a memory of its own, its schedule written beside the deck.
    let deck_path = format!("Learning/{title}/Atoms/Decks/Check deck.md");
    let deck_text = format!(
        "---\ntype: memory-deck\nlesson: \"[[{title}]]\"\nrequires: [\"[[New skill]]\"]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning]\n  - name: production\n    kind: cloze\n    front: [sentence]\n---\n\n## 食べる\nid: taberu\nword: 食べる\nreading: たべる\nsentence: 毎朝パンを{{{{c1::食べ}}}}ます。\n\n### Meaning\nto eat\n"
    );
    let scans = look(&view, cx, |p, _| p.scans);
    let _ = std::fs::create_dir_all(vault.join(&deck_path).parent().unwrap_or(&vault));
    let _ = std::fs::write(vault.join(&deck_path), &deck_text);
    crate::index::of(&vault).touched([deck_path.clone()]);
    scanned(&d, &view, scans, cx).await;
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let cards: Vec<(String, String, String)> =
        data.atoms.iter().filter(|a| a.card.is_some()).map(|a| (a.title.clone(), a.question.clone(), a.note_path().to_owned())).collect();
    d.ok(
        "a deck's card is read as one memory per review, the cloze's gap hidden",
        cards.len() == 2
            && cards[0].0 == "食べる"
            && cards[1].0 == "食べる · production"
            && cards[1].1 == "毎朝パンを[…]ます。"
            && cards.iter().all(|c| c.2 == deck_path),
        format!("{cards:?}"),
    );
    with(&d, &view, cx, |p, window, cx| p.start_review(None, window, cx));
    d.frames(150, cx).await;
    // Rate whatever comes before the card (a memory missed earlier may be due), up to a few.
    for _ in 0..4 {
        let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
        if review.as_ref().is_none_or(|r| r.0 == "食べる") {
            break;
        }
        d.key(49, " ", 0);
        d.frames(60, cx).await;
        d.key(20, "3", 0);
        d.frames(120, cx).await;
    }
    let (_, _, _, review) = look(&view, cx, |p, _| p.shown_for_test());
    d.ok("a deck card comes up in the review", review.as_ref().is_some_and(|r| r.0 == "食べる"), format!("{review:?}"));
    d.key(49, " ", 0);
    d.frames(100, cx).await;
    d.shot("review-deck-card", None, cx).await;
    d.key(20, "3", 0);
    let schedule_path = learn::deck::schedule_path(&deck_path);
    let written = d.until(5000, cx, |_| read(&vault, &schedule_path).contains("taberu · recognition")).await.is_some();
    let schedule = read(&vault, &schedule_path);
    d.ok(
        "rating a card writes its line in the deck's schedule note, and leaves the deck as written",
        written && schedule.contains("type: memory-schedule") && schedule.contains("reps=1") && read(&vault, &deck_path) == deck_text,
        &schedule,
    );
    let library = look(&view, cx, |p, _| p.library_for_test().clone());
    let data = &library.lessons[0];
    let reviewed = data.atom_named("食べる").map(|i| data.atoms[i].memory.reps);
    d.ok("the card's review is in the library at once", reviewed == Some(1), format!("{reviewed:?}"));
    with(&d, &view, cx, |p, _, cx| p.end_session(cx));
    d.frames(60, cx).await;

    deck_stages(&mut d, &view, &vault, title, cx).await;
    // Phase 2's screens: the Cards tab, the map's moons of cards, the Settings tab (`check_cards`).
    super::check_cards::deck_screens(&mut d, &view, &vault, title, cx).await;
    // A course the size of a real language course, within frame budgets (`perf::check`).
    super::perf::check(&mut d, &view, &vault, cx).await;

    // A real lesson, when given (`NOTOLIBRA_LEARN_EXAMPLE=<a lesson's folder>`): copied into the
    // scratch vault and pictured, with its memories gathered in their own colour.
    if let Some(example) = std::env::var_os("NOTOLIBRA_LEARN_EXAMPLE").map(PathBuf::from) {
        let name = example.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let target = vault.join("Learning").join(&name);
        let copied = copy_dir(&example, &target).is_ok();
        let scans = look(&view, cx, |p, _| p.scans);
        crate::index::of(&vault).touched([format!("Learning/{name}/{name}.md")]);
        scanned(&d, &view, scans, cx).await;
        let path = format!("Learning/{name}/{name}.md");
        with(&d, &view, cx, |p, _, cx| p.show_lesson(&path, cx));
        d.frames(200, cx).await;
        let settled = d.until(6000, cx, |cx| cx.update(|cx| !graph.read(cx).nodes_for_test().1)).await.is_some();
        let (nodes, _) = cx.update(|cx| graph.read(cx).nodes_for_test());
        // Memories and single-skill quizzes orbit their skill, close beside it.
        let moons = cx.update(|cx| graph.read(cx).moons_for_test());
        let close = moons.iter().all(|m| (m.2 - 34.).abs() < 10.);
        d.ok(
            "the example lesson's memories and quizzes orbit their skills",
            copied && settled && !moons.is_empty() && close,
            format!("{} moons, far: {:?}", moons.len(), moons.iter().filter(|m| (m.2 - 34.).abs() >= 10.).collect::<Vec<_>>()),
        );
        let edges: Vec<(usize, usize)> = cx
            .update(|cx| graph.read(cx).edges_for_test())
            .into_iter()
            .filter(|e| e.2 == crate::learn::graph_view::EdgeKind::Requires)
            .map(|e| (e.0, e.1))
            .collect();
        let rightward = edges.iter().all(|&(a, b)| nodes[a].2 + 20. < nodes[b].2);
        d.ok(
            "every edge between skills runs left to right, prerequisite to dependent",
            rightward,
            format!(
                "{:?}",
                edges
                    .iter()
                    .filter(|&&(a, b)| nodes[a].2 + 20. >= nodes[b].2)
                    .map(|&(a, b)| (nodes[a].0.clone(), nodes[a].2, nodes[b].0.clone(), nodes[b].2))
                    .collect::<Vec<_>>()
            ),
        );
        d.shot("example", None, cx).await;
        let scale_before = cx.update(|cx| graph.read(cx).scale_for_test());
        let graph_for_zoom = graph.clone();
        d.with_window(cx, |_, cx| graph_for_zoom.update(cx, |g, cx| g.zoom_centre(1.6, cx)));
        d.frames(150, cx).await;
        let scale_after = cx.update(|cx| graph.read(cx).scale_for_test());
        d.ok(
            "the map zooms about its centre",
            (scale_after / scale_before - 1.6).abs() < 0.01 || scale_after >= 5.9,
            format!("{scale_before} → {scale_after}"),
        );
        d.shot("example-zoomed", None, cx).await;
        with(&d, &view, cx, |p, _, cx| {
            p.map_all = true;
            cx.notify();
        });
        d.frames(200, cx).await;
        let _ = d.until(6000, cx, |cx| cx.update(|cx| !graph.read(cx).nodes_for_test().1)).await;
        let graph_for_fit = graph.clone();
        d.with_window(cx, |_, cx| graph_for_fit.update(cx, |g, cx| g.fit(cx)));
        d.frames(120, cx).await;
        let regions = cx.update(|cx| graph.read(cx).regions_for_test());
        let worst = regions
            .iter()
            .map(|(start, pieces)| crate::learn::graph_view::turns(*start, pieces).unwrap_or(f32::INFINITY))
            .fold(0f32, f32::max);
        d.ok(
            "the whole map draws each lesson in an outline without a corner",
            regions.len() >= 2 && worst < 1e-2,
            format!("{} regions, sharpest turn {worst} rad", regions.len()),
        );
        d.shot("example-all-lessons", None, cx).await;
        with(&d, &view, cx, |p, _, cx| {
            p.map_all = false;
            cx.notify();
        });
        d.frames(200, cx).await;
        let graph_for_fit = graph.clone();
        d.with_window(cx, |_, cx| graph_for_fit.update(cx, |g, cx| g.fit(cx)));
        d.frames(150, cx).await;
        // The bar's unit popup.
        with(&d, &view, cx, |p, _, cx| p.toggle_progress(cx));
        d.frames(150, cx).await;
        let (_, open, _) = look(&view, cx, |p, _| p.chrome_for_test());
        d.ok("Progress opens its panel above the bar", open, open);
        d.shot("example-progress", None, cx).await;
        d.key(53, "\u{1b}", 0);
        d.frames(100, cx).await;
        let (_, open, _) = look(&view, cx, |p, _| p.chrome_for_test());
        d.ok("Escape closes the Progress panel", !open, open);
        // Markdown everywhere a note's text shows: a memory's question (math) in the panel,
        // then a quiz's prompt, options and explanation (math and code). The scratch copy only.
        let tanh = format!("Learning/{name}/Atoms/Memory/Derivative of tanh.md");
        with(&d, &view, cx, |p, _, cx| p.select_atom(Some(tanh.clone()), cx));
        d.frames(200, cx).await;
        d.shot("example-detail", None, cx).await;
        // A skill with a long title and description: the card shows the whole
        // title, and its description scrolls under the wheel.
        let long = format!("Learning/{name}/Atoms/Skills/Rebuild micrograd's Value engine and MLP from a blank file and train it.md");
        with(&d, &view, cx, |p, _, cx| p.select_atom(Some(long.clone()), cx));
        d.frames(200, cx).await;
        d.shot("example-card", None, cx).await;
        let (at, max) = look(&view, cx, |p, cx| {
            (
                p.card_at.get().map(|(l, t)| {
                    let o = p.graph.read(cx).origin_for_test();
                    point(o.x + px(l + 120.), o.y + px(t + 170.))
                }),
                p.card_scroll.max_offset().y,
            )
        });
        if let Some(at) = at {
            d.with_window(cx, |window, cx| {
                window.dispatch_event(
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: at,
                        delta: ScrollDelta::Pixels(point(px(0.), px(-90.))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                    }),
                    cx,
                )
            });
        }
        d.frames(30, cx).await;
        let scrolled = look(&view, cx, |p, _| p.card_scroll.offset().y);
        d.ok(
            "a card's long description scrolls under the wheel",
            max > px(0.) && scrolled < px(0.),
            format!("room {max:?}, scrolled {scrolled:?}, at {at:?}"),
        );
        d.shot("example-card-scrolled", None, cx).await;
        // To the end: the scrollbar's thumb follows the text down.
        if let Some(at) = at {
            for _ in 0..6 {
                d.with_window(cx, |window, cx| {
                    window.dispatch_event(
                        PlatformInput::ScrollWheel(ScrollWheelEvent {
                            position: at,
                            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
                            modifiers: Modifiers::default(),
                            touch_phase: TouchPhase::Moved,
                        }),
                        cx,
                    )
                });
                d.frames(4, cx).await;
            }
        }
        d.frames(20, cx).await;
        d.shot("example-card-end", None, cx).await;
        // A long list (the diagnostic's skills): the thumb at the top, then lower after a scroll.
        let diagnostic = format!("Learning/{name}/Atoms/Quizzes/Diagnostic {name}.md");
        with(&d, &view, cx, |p, _, cx| p.select_atom(Some(diagnostic.clone()), cx));
        d.frames(120, cx).await;
        let at = look(&view, cx, |p, cx| {
            p.card_at.get().map(|(l, t)| {
                let o = p.graph.read(cx).origin_for_test();
                point(o.x + px(l + 120.), o.y + px(t + 200.))
            })
        });
        if let Some(at) = at {
            for _ in 0..2 {
                d.with_window(cx, |window, cx| {
                    window.dispatch_event(
                        PlatformInput::ScrollWheel(ScrollWheelEvent {
                            position: at,
                            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
                            modifiers: Modifiers::default(),
                            touch_phase: TouchPhase::Moved,
                        }),
                        cx,
                    )
                });
                d.frames(4, cx).await;
            }
        }
        d.frames(10, cx).await;
        d.shot("example-card-list", None, cx).await;
        with(&d, &view, cx, |p, _, cx| p.select_atom(None, cx));
        let hovered = graph.clone();
        let long_node = long.clone();
        d.with_window(cx, |_, cx| hovered.update(cx, |g, cx| g.hover_for_test(Some(&long_node), cx)));
        d.frames(60, cx).await;
        d.shot("example-hover", None, cx).await;
        // Every node, hovered, shows its circle: no other label is drawn over it.
        let paths = cx.update(|cx| graph.read(cx).node_paths_for_test());
        let mut covered = Vec::new();
        for path in &paths {
            let g = graph.clone();
            let p = path.clone();
            d.with_window(cx, |_, cx| g.update(cx, |g, cx| g.hover_for_test(Some(&p), cx)));
            d.frames(4, cx).await;
            if cx.update(|cx| graph.read(cx).covered_for_test(path)) == Some(true) {
                covered.push(path.rsplit('/').next().unwrap_or(path).to_owned());
            }
        }
        d.ok(
            "a hovered node is never covered by another node's label",
            covered.is_empty() && !paths.is_empty(),
            format!("{} nodes, covered: {covered:?}", paths.len()),
        );
        let unhover = graph.clone();
        d.with_window(cx, |_, cx| unhover.update(cx, |g, cx| g.hover_for_test(None, cx)));
        // Its first quiz (not a diagnostic), by name.
        let mut quizzes: Vec<String> = std::fs::read_dir(target.join("Atoms/Quizzes"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|f| f.starts_with("Quiz ") && f.ends_with(".md"))
            .collect();
        quizzes.sort();
        let quiz = format!("Learning/{name}/Atoms/Quizzes/{}", quizzes.first().cloned().unwrap_or_default());
        with(&d, &view, cx, |p, window, cx| p.start_test(&quiz, window, cx));
        d.frames(150, cx).await;
        // The copy may already be part-way (a quiz goes on where it was left).
        let first = look(&view, cx, |p, _| p.test_for_test()).map_or(0, |r| r.1);
        d.key(18, "1", 0);
        d.frames(60, cx).await;
        d.key(124, "\u{F703}", 0);
        d.frames(100, cx).await;
        d.key(19, "2", 0);
        d.frames(100, cx).await;
        d.key(123, "\u{F702}", 0);
        d.frames(200, cx).await;
        let run = look(&view, cx, |p, _| p.test_for_test());
        d.ok(
            "the example's quiz opens on its first unanswered question and moves both ways",
            run.as_ref().is_some_and(|r| r.1 == first && r.2 == Some(0) && !r.3),
            format!("{run:?}, started at {first}"),
        );
        d.shot("example-question", None, cx).await;
        with(&d, &view, cx, |p, _, cx| p.end_test(cx));
        d.frames(100, cx).await;
        // Back, in the bar: the lessons again, with their list.
        with(&d, &view, cx, |p, _, cx| p.back(cx));
        d.frames(150, cx).await;
        let (page, _, _, _) = look(&view, cx, |p, _| p.shown_for_test());
        let (list, _, _) = look(&view, cx, |p, _| p.chrome_for_test());
        let example_lesson = format!("Learning/{name}/{name}.md");
        d.ok(
            "Back from the map returns to the lesson's course page, with the lesson list",
            page == Page::Course(example_lesson.clone()) && list,
            format!("{page:?}, list {list}"),
        );
        explainers(&mut d, &view, &target, &name, cx).await;
        // Its dashboard, once its explainers have been read through.
        with(&d, &view, cx, |p, _, cx| p.show_course(&example_lesson, cx));
        d.frames(200, cx).await;
        let report = look(&view, cx, |p, _| p.course_for_test());
        log::info!("learn: the example's dashboard: {report:?}");
        d.ok(
            "the example's course page reads its explainers with their progress",
            report.as_ref().is_some_and(|r| r.rows.len() >= 8 && r.rows.iter().all(|row| row.fraction > 0.)),
            format!("{report:?}"),
        );
        d.shot("example-course-page", None, cx).await;
    }
    crate::checks::learn::check_course_ui::run(&mut d, &view, &vault, cx).await;
    pipeline(&mut d, &view, &vault, &claude_log, cx).await;
    d.summary();
}

/// The lesson's dashboard with what the run has done so far: its skills
/// (the one worked on, the one last worked on), its explainers with how far
/// each was read, five a page, and its memories matching the queue.
/// The atoms a lesson's queue holds now, by title.
fn queued(view: &Entity<LearnPane>, li: usize, cx: &mut AsyncApp) -> Vec<String> {
    look(view, cx, |p, _| {
        let library = p.library_for_test();
        let data = &library.lessons[li];
        library
            .queue(&p.scheduler, chrono::Utc::now(), Some(li))
            .into_iter()
            .filter_map(|q| if let learn::library::Item::Memory(i) = q.item { Some(data.atoms[i].title.clone()) } else { None })
            .collect()
    })
}

/// Rates what the review shows (a memory: Space, then Good; a `type` review: Return, then
/// Good) until `stop` holds, at most `n` times.
async fn review_until(d: &mut Driver, view: &Entity<LearnPane>, n: usize, cx: &mut AsyncApp, stop: impl Fn(&LearnPane) -> bool) -> bool {
    for _ in 0..n {
        if look(view, cx, |p, _| stop(p)) {
            return true;
        }
        let (_, _, _, shown) = look(view, cx, |p, _| p.shown_for_test());
        if shown.is_none() {
            return false;
        }
        if look(view, cx, |p, _| p.first_look_for_test()) {
            d.key(49, " ", 0);
        } else if look(view, cx, |p, _| p.typed_for_test().is_some()) {
            d.key(36, "\r", 0);
            d.frames(60, cx).await;
            d.key(20, "3", 0);
        } else {
            d.key(49, " ", 0);
            d.frames(60, cx).await;
            d.key(20, "3", 0);
        }
        d.frames(120, cx).await;
    }
    look(view, cx, |p, _| stop(p))
}

/// Decks, phase 2 (docs/learn-language-courses.md, section 2): cards wait for where they are
/// taught (Mark done on the content item), a first look then Continue, stages, a sense added
/// by a second deck, and a `type` review's answer box typed into with real keys.
async fn deck_stages(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, title: &str, cx: &mut AsyncApp) {
    let folder = format!("Learning/{title}");
    let skill_path = format!("{folder}/Atoms/Skills/Read the check book.md");
    let skill = format!(
        "---\ntype: skill-atom\nlesson: \"[[{title}]]\"\nbloom: remember\nrequires: [\"[[New skill]]\"]\ncontent:\n  - kind: reading\n    source: \"[[Check book.pdf]]\"\n    range: \"pp. 1–20\"\n  - kind: reading\n    source: \"[[Check novel.pdf]]\"\n    range: \"pp. 1–5\"\n---\n# Read the check book\n\nRead its first chapter.\n"
    );
    let deck_path = format!("{folder}/Atoms/Decks/Taught deck.md");
    let deck = format!(
        "---\ntype: memory-deck\nlesson: \"[[{title}]]\"\ntaught_in: \"[[Check book.pdf#page=12]]\"\nfields: [word, reading, meaning]\nreviews:\n  - name: recognition\n    front: [word]\n    back: [reading, meaning]\n  - name: production\n    kind: type\n    front: [meaning]\n    back: [word]\n---\n\n## 書く\nid: kaku\nword: 書く\nreading: かく\nmeaning: to write\n\n### Examples\n- 手紙を**書き**ました。 I wrote a letter.\n\n## する\nid: suru\nword: する\nreading: する\nsenses:\n  - {{ sense: 0, gloss: \"to do\" }}\n"
    );
    let novel_path = format!("{folder}/Atoms/Decks/Novel deck.md");
    let novel = format!(
        "---\ntype: memory-deck\nlesson: \"[[{title}]]\"\ntaught_in: \"[[Check novel.pdf#page=3]]\"\n---\n\n## [[suru]]\nsenses:\n  - {{ sense: 3, gloss: \"to put on (a tie)\", example: \"ネクタイをする。\" }}\n"
    );
    let scans = look(view, cx, |p, _| p.scans);
    for (path, text) in [(&skill_path, &skill), (&deck_path, &deck), (&novel_path, &novel)] {
        let _ = std::fs::create_dir_all(vault.join(path).parent().unwrap_or(vault));
        let _ = std::fs::write(vault.join(path), text);
    }
    crate::index::of(vault).touched([skill_path.clone(), deck_path.clone(), novel_path.clone()]);
    scanned(d, view, scans, cx).await;
    let li = look(view, cx, |p, _| p.library_for_test().lessons.iter().position(|l| l.lesson.title == title)).unwrap_or(0);
    let state = |name: &str| {
        let name = name.to_owned();
        move |p: &LearnPane, _: &App| {
            let data = &p.library_for_test().lessons[li];
            data.atom_named(&name).map(|i| (data.is_taught(i), data.card_state(&p.scheduler, i, chrono::Utc::now())))
        }
    };
    let before = queued(view, li, cx);
    let kaku = look(view, cx, state("書く"));
    d.ok(
        "a card taught in a place isn't queued before the learner is past it",
        !before.iter().any(|t| t.starts_with("書く") || t.starts_with("する")) && kaku == Some((false, learn::cards::CardState::New)),
        format!("{before:?} {kaku:?}"),
    );
    let sense = look(view, cx, |p, _| {
        let data = &p.library_for_test().lessons[li];
        data.atom_named("する · sense 3").map(|i| (data.atoms[i].question.clone(), data.atoms[i].answer.clone(), data.is_taught(i)))
    });
    d.ok(
        "a second deck's reference adds a sense to the card, with its own review, not taught until that deck's place",
        sense.as_ref().is_some_and(|(q, a, taught)| q.contains("ネクタイを**する**") && a == "to put on (a tie)" && !taught),
        format!("{sense:?}"),
    );

    // Mark done on the content item: pages 1–20 reach page 12.
    with(d, view, cx, |p, window, cx| p.open_skill(&skill_path, window, cx));
    d.frames(150, cx).await;
    with(d, view, cx, |p, _, cx| p.mark_content_done(0, cx));
    d.frames(60, cx).await;
    let taught = look(view, cx, state("書く"));
    let marked = d.until(3000, cx, |_| read(vault, &skill_path).contains("studied")).await.is_some();
    let after = queued(view, li, cx);
    d.ok(
        "Mark done on its content item teaches the card: queued, its later stage not yet",
        marked
            && taught == Some((true, learn::cards::CardState::TaughtNotStarted))
            && after.iter().any(|t| t == "書く")
            && !after.iter().any(|t| t.contains("production")),
        format!("{taught:?} {after:?}"),
    );

    // The review: its first look shows every field, then Continue (Space).
    with(d, view, cx, |p, window, cx| p.start_review(Some(li), window, cx));
    d.frames(150, cx).await;
    let looking = review_until(d, view, 8, cx, |p| p.first_look_for_test()).await;
    let (_, _, _, shown) = look(view, cx, |p, _| p.shown_for_test());
    // Its text is every field: the reading and the meaning (the word is the heading above).
    let fields = look(view, cx, |p, _| {
        p.docs
            .borrow()
            .keys()
            .any(|k| k.contains("#first-look\u{0}") && (k.contains("かく") && k.contains("to write") || k.contains("to do")))
    });
    d.ok(
        "a taught card's first look shows every field, then Continue",
        looking && fields && shown.as_ref().is_some_and(|s| s.0 == "書く" || s.0 == "する"),
        format!("{shown:?}"),
    );
    d.shot("review-first-look", None, cx).await;
    let first = shown.map(|s| s.0).unwrap_or_default();
    d.key(49, " ", 0);
    d.frames(150, cx).await;
    let schedule_path = learn::deck::schedule_path(&deck_path);
    let id = if first == "書く" { "kaku" } else { "suru" };
    let seen = d
        .until(5000, cx, |_| {
            read(vault, &schedule_path)
                .lines()
                .any(|l| l.contains(&format!("{id} · recognition")) && l.contains("seen=") && l.contains("s=-") && l.contains("reps=0"))
        })
        .await
        .is_some();
    let logged = d.until(3000, cx, |_| review_log(vault, &folder).contains(&format!("[[{first}]] · first look"))).await.is_some();
    d.ok("Continue records the first look (seen=, no FSRS review) and logs it", seen && logged, read(vault, &schedule_path));
    // The other card's look, then the review waits for their first reviews (ten minutes on).
    let _ = review_until(d, view, 6, cx, |p| p.first_look_for_test()).await;
    d.key(49, " ", 0);
    d.frames(150, cx).await;
    let _ = review_until(d, view, 6, cx, |p| p.session.as_ref().is_some_and(|s| s.shown.is_none())).await;
    let waiting = look(view, cx, |p, _| p.session.as_ref().and_then(|s| s.waiting));
    let first_review = look(view, cx, |p, _| {
        let data = &p.library_for_test().lessons[li];
        data.atom_named("書く").and_then(|i| data.first_review_at(i))
    });
    let later =
        first_review.is_some_and(|at| (at - chrono::Utc::now()).num_minutes() >= 8 && (at - chrono::Utc::now()).num_minutes() <= 10);
    let now_queued = queued(view, li, cx);
    d.ok(
        "a first review comes ten minutes after the look, not now: the review waits",
        later && waiting.is_some() && !now_queued.iter().any(|t| t == "書く" || t == "する"),
        format!("first review {first_review:?}, waiting {waiting:?}, queued {now_queued:?}"),
    );
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(60, cx).await;

    // Stages: production waits for recognition's stability (3 days), then starts.
    let now = chrono::Utc::now();
    let time = |t: chrono::DateTime<chrono::Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    // Its recognition reviewed four days ago, at a given stability (as the schedule note keeps it).
    let set = |stability: f32| {
        let line = format!(
            "- kaku · recognition · s={stability} d=5 sf={stability} last={} due={} reps=2 lapses=0 score=1 seen={}",
            time(now - chrono::Duration::days(4)),
            time(now + chrono::Duration::days(2)),
            time(now - chrono::Duration::days(5))
        );
        let text = read(vault, &schedule_path);
        let mut lines: Vec<String> = text.lines().filter(|l| !l.starts_with("- kaku · recognition")).map(str::to_owned).collect();
        lines.push(line);
        format!("{}\n", lines.join("\n"))
    };
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(&schedule_path), set(1.5));
    crate::index::of(vault).touched([schedule_path.clone()]);
    scanned(d, view, scans, cx).await;
    let early = queued(view, li, cx);
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(&schedule_path), set(4.));
    crate::index::of(vault).touched([schedule_path.clone()]);
    scanned(d, view, scans, cx).await;
    let later = queued(view, li, cx);
    d.ok(
        "a card's second review (production) waits for its first review's stability, then starts",
        !early.iter().any(|t| t == "書く · production") && later.iter().any(|t| t == "書く · production"),
        format!("at 1.5 days {early:?}; at 4 days {later:?}"),
    );
    // The second deck's place reached: its sense is taught (it waits for the word's first review).
    with(d, view, cx, |p, window, cx| p.open_skill(&skill_path, window, cx));
    d.frames(100, cx).await;
    with(d, view, cx, |p, _, cx| p.mark_content_done(1, cx));
    d.frames(60, cx).await;
    let sense = look(view, cx, state("する · sense 3"));
    d.ok(
        "the sense is taught where the second deck says, and waits for the word's first review",
        sense == Some((true, learn::cards::CardState::New)),
        format!("{sense:?}"),
    );

    // A `type` review: the answer typed with real keys, checked with Return, a near miss shown.
    let typed_path = format!("{folder}/Atoms/Decks/Typed deck.md");
    let typed = format!(
        "---\ntype: memory-deck\nlesson: \"[[{title}]]\"\nrequires: [\"[[New skill]]\"]\nreviews:\n  - name: spelling\n    kind: type\n    front: [meaning]\n    back: [word]\n---\n\n## taberu\nid: taberu-typed\nword: taberu\nmeaning: to eat, in rōmaji\n"
    );
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::write(vault.join(&typed_path), &typed);
    crate::index::of(vault).touched([typed_path.clone()]);
    scanned(d, view, scans, cx).await;
    with(d, view, cx, |p, window, cx| p.start_review(Some(li), window, cx));
    d.frames(150, cx).await;
    let reached =
        review_until(d, view, 8, cx, |p| p.typed_for_test().is_some() && p.shown_for_test().3.is_some_and(|s| s.0 == "taberu")).await;
    d.frames(60, cx).await;
    d.type_text("tabru");
    d.frames(100, cx).await;
    let text = look(view, cx, |p, cx| p.session.as_ref().and_then(|s| s.answer.as_ref()).map(|a| a.read(cx).text(cx)));
    d.ok("a type review's answer box takes typing", reached && text.as_deref() == Some("tabru"), format!("{reached} {text:?}"));
    d.key(36, "\r", 0);
    d.frames(150, cx).await;
    let checked = look(view, cx, |p, _| p.typed_for_test());
    d.ok(
        "Return checks the answer against the field: a near miss, its difference shown",
        checked == Some(("tabru".to_owned(), Some(learn::typed::Verdict::Near))),
        format!("{checked:?}"),
    );
    d.shot("review-type-answer", None, cx).await;
    d.key(20, "3", 0);
    let typed_schedule = learn::deck::schedule_path(&typed_path);
    let rated = d
        .until(5000, cx, |_| {
            read(vault, &typed_schedule).contains("taberu-typed · spelling") && read(vault, &typed_schedule).contains("reps=1")
        })
        .await
        .is_some();
    d.ok("the learner rates it as any review, written to its schedule", rated, read(vault, &typed_schedule));
    with(d, view, cx, |p, _, cx| p.end_session(cx));
    d.frames(60, cx).await;
}

async fn dashboard(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, lesson_path: &str, title: &str, cx: &mut AsyncApp) {
    // More explainers than a page holds.
    let scans = look(view, cx, |p, _| p.scans);
    let mut written = Vec::new();
    for n in 1..=4 {
        let file = format!("Learning/{title}/Content/Extra {n}.html");
        let page = format!(
            "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Extra {n}</title>\n<script src=\"explainer.js\"></script>\n<header><h1>Extra {n}</h1></header>\n<section><h2>Only</h2><p>A short page.</p></section>\n"
        );
        let _ = std::fs::write(vault.join(&file), page);
        written.push(file);
    }
    crate::index::of(vault).touched(written);
    scanned(d, view, scans, cx).await;
    with(d, view, cx, |p, _, cx| p.show_course(lesson_path, cx));
    d.frames(200, cx).await;
    let (page, _, _, _) = look(view, cx, |p, _| p.shown_for_test());
    let (list, _, _) = look(view, cx, |p, _| p.chrome_for_test());
    d.ok("a lesson in the list opens its course page", page == Page::Course(lesson_path.to_owned()), format!("{page:?}, list {list}"));
    let Some(report) = look(view, cx, |p, _| p.course_for_test()) else {
        d.ok("the course page reads the lesson", false, "no report");
        return;
    };
    log::info!("learn: the dashboard: {report:?}");
    // Progress: the skill worked on is the first not passed; the last worked on, the one known last.
    d.ok(
        "the course page names the skill worked on and the one worked on last",
        report.current.as_deref() == Some("New skill") && report.last.as_deref() == Some("New skill 2"),
        format!("current {:?}, last {:?}", report.current, report.last),
    );
    // Explainers: the skill's first, then the Content folder's others; each row's progress is what was kept.
    let records = look(view, cx, |p, _| p.reading_records_for_test());
    let reading = report.rows.iter().find(|r| r.path.ends_with("/Reading page.html"));
    let kept = reading.and_then(|r| records.get(&r.path)).map(|p| p.furthest);
    d.ok(
        "the course page reads the explainers (the skill's first) with each one's kept progress",
        report.rows.first().is_some_and(|r| r.title == "New skill")
            && report.rows.len() >= 7
            && reading.zip(kept).is_some_and(|(r, f)| (r.fraction - f).abs() < 1e-3 && f > 0.),
        format!("{:?}", report.rows.iter().map(|r| (r.title.clone(), r.status, r.fraction)).collect::<Vec<_>>()),
    );
    d.shot("course-page", None, cx).await;
    // Memory: today's count is the map's Review count; the miss is listed.
    let library = look(view, cx, |p, _| p.library_for_test().clone());
    let scheduler = look(view, cx, |p, _| p.scheduler.clone());
    let li = library.lesson_at(lesson_path).unwrap_or(0);
    let queued = library
        .queue(&scheduler, chrono::Utc::now(), Some(li))
        .iter()
        .filter(|q| matches!(q.item, learn::library::Item::Memory(_)))
        .count();
    let missed: Vec<String> = report.summary.missed.iter().map(|&i| library.lessons[li].atoms[i].title.clone()).collect();
    d.ok(
        "the memory section's counts match the queue, and a memory missed is listed",
        report.memories_today == queued && report.summary.total == 1 && missed == ["New memory"],
        format!("{} today (queue {queued}), {:?}, missed {missed:?}", report.memories_today, report.summary),
    );
    // A row opens its explainer; back returns to the dashboard.
    let first = report.rows.first().map(|r| r.path.clone()).unwrap_or_default();
    with(d, view, cx, |p, _, cx| p.open_explainer_page(&first, cx));
    let opened = d.until(5000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == first))).await.is_some();
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(100, cx).await;
    let (page, _, _, _) = look(view, cx, |p, _| p.shown_for_test());
    d.ok(
        "an explainer opened from the course page goes back to it",
        opened && page == Page::Course(lesson_path.to_owned()),
        format!("{page:?}"),
    );
}

/// The example lesson's explainers, each drawn in Learn: every figure runs
/// and mounts without an error, the page draws as many sections and figures
/// as the model has (folded sections opened), and it's pictured top to
/// bottom (`native-learn-window-explainer-<n>-<k>.png`, `n` in file-name
/// order) for comparing with the browser's.
async fn explainers(d: &mut Driver, view: &Entity<LearnPane>, lesson: &Path, name: &str, cx: &mut AsyncApp) {
    let mut files: Vec<String> = std::fs::read_dir(lesson.join("Content"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| f.ends_with(".html"))
        .collect();
    files.sort();
    d.ok("the example lesson has explainers", !files.is_empty(), lesson.display());
    let mut interactions = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let path = format!("Learning/{name}/Content/{file}");
        with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
        let loaded = d
            .until(15_000, cx, |cx| {
                look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.0 + r.drawn.1 > 0))
            })
            .await
            .is_some();
        d.frames(300, cx).await;
        let Some(report) = look(view, cx, |p, _| p.explainer_for_test()) else {
            d.ok(&format!("{file}: drawn in Learn"), false, "not loaded");
            continue;
        };
        log::info!(
            "learn: {file}: {} sections, {} figures ({} programs, {} mounted) in {:.0} ms; {} problems",
            report.sections,
            report.figures,
            report.programs,
            report.mounted,
            report.millis,
            report.problems.len()
        );
        for problem in &report.problems {
            log::info!("learn: {file}: problem: {problem}");
        }
        d.ok(
            &format!("{file}: every figure runs and mounts without an error"),
            loaded && report.mounted == report.programs && report.failed.is_empty(),
            format!("{report:?}"),
        );
        // Pictured from the top, a window's height at a time.
        let mut k = 0;
        loop {
            d.shot(&format!("explainer-{}-{k}", i + 1), None, cx).await;
            let (y, max, top) = look(view, cx, |p, _| p.explainer_scroll_for_test()).unwrap_or((0., 0., 0.));
            log::info!("learn: shot explainer-{}-{k} scrolled {y} of {max}, the page's frame at {top}", i + 1);
            if y >= max - 1. || k >= 20 {
                break;
            }
            k += 1;
            with(d, view, cx, |p, _, cx| p.scroll_explainer_for_test((y + 760.).min(max), cx));
            d.frames(150, cx).await;
        }
        with(d, view, cx, |p, _, cx| p.open_all_details_for_test(true, cx));
        d.frames(300, cx).await;
        let report = look(view, cx, |p, _| p.explainer_for_test());
        d.ok(
            &format!("{file}: drawn with as many sections and figures as its model has"),
            report.as_ref().is_some_and(|r| r.drawn == (r.sections, r.figures) && r.sections > 0),
            format!("{report:?}"),
        );
        with(d, view, cx, |p, _, cx| p.open_all_details_for_test(false, cx));
        // Its figures driven, logged for the browser's replay (explainer/checks.rs).
        crate::checks::learn::explainer::checks::interactions(d, view, file, &mut interactions, cx).await;
    }
    crate::checks::learn::explainer::checks::write_log(d, &interactions);
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    d.frames(100, cx).await;
    // Agents' view of the same pages (`view_explainer`, `explainer_figure`).
    if let Some(vault) = lesson.parent().and_then(Path::parent) {
        crate::checks::learn::explainer::checks::agent_view(d, vault, name, &files, None, cx).await;
    }
}

/// Question types (docs/learn-questions.md): a test with one question of each
/// type, the free response timed: each answered through the real input path
/// (keys into the embedded note and code editors), the code question's file
/// made from its starter and its check run on submit only, the clock going
/// over without locking, finishing with grades waiting, a self grade, the
/// tutor's `grade_answers` through the fake Claude, and the score recorded once.
async fn question_types(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, log: &Path, tutor: &str, title: &str, cx: &mut AsyncApp) {
    let folder = format!("Learning/{title}");
    // The pool refuses a free response with no rubric.
    let skip = logged(log, "tool-result").len();
    let no_rubric = "## Q\n\n- type: free-response\n- bloom: understand\n- difficulty: 2\n- source: \"https://example.com/book#ex-2\"\n- provenance: textbook\n\nWhy check?\n\n### Answer\n\nTo know.\n\n### Explanation\n\nKnowing.\n";
    send(
        d,
        vault,
        tutor,
        &format!("TOOL add_pool_questions {}", serde_json::json!({ "objective": "Check skill", "questions": no_rubric })),
        cx,
    )
    .await;
    let r = results(d, log, skip, 1, cx).await;
    let refused = r.first().is_some_and(|v| v["isError"] == true && v["text"].as_str().is_some_and(|t| t.contains("Rubric")));
    d.ok("add_pool_questions checks each type's parts: a free response needs a rubric", refused, format!("{r:?}"));

    // The test, as the quiz writer would assemble it, and the code question's check script.
    let questions = "## Question 1\n\n- type: multiple-choice\n- objective: [[Check skill]]\n- difficulty: 2\n\nWhich is the check?\n\n- [x] This one\n- [ ] That one\n- [ ] Neither\n\n### Explanation\n\nIt is this one.\n\n## Question 2\n\n- type: free-response\n- objective: [[Check skill]]\n- difficulty: 3\n- time: 1m\n\nWhy does the check apply?\n\n### Answer\n\nBecause the skill applies the check.\n\n### Rubric\n\n- Says the skill applies it (1).\n\n### Explanation\n\nThe skill applies the check.\n\n## Question 3\n\n- type: code\n- objective: [[Check skill]]\n- difficulty: 4\n- language: python\n- file: Exercises/Types/add.py\n- check: sh check_add.sh\n\nWrite `add`.\n\n### Starter\n\n```python\ndef add(a, b):\n    return 0\n```\n\n### Answer\n\n```python\ndef add(a, b):\n    return a + b\n```\n\n### Explanation\n\nIt adds them.\n";
    let quiz = format!("{folder}/Atoms/Quizzes/Quiz Types.md");
    let exercise = vault.join(format!("{folder}/Exercises/Types"));
    let _ = std::fs::create_dir_all(&exercise);
    // Each run leaves a mark, so the check can tell when it ran.
    let _ = std::fs::write(
        exercise.join("check_add.sh"),
        "echo x >> runs.txt\nif grep -q 'a + b' add.py; then echo 'ok add returns a + b'; exit 0; fi\necho \"FAIL add: expected a + b, got: $(grep return add.py)\"\nexit 1\n",
    );
    let runs = || std::fs::read_to_string(exercise.join("runs.txt")).unwrap_or_default().lines().count();
    let scans = look(view, cx, |p, _| p.scans);
    let _ = std::fs::write(
        vault.join(&quiz),
        learn::test_atom::new_note(learn::test_atom::TestKind::Quiz, "Quiz Types", title, &[("Check skill".into(), None)], Some(questions)),
    );
    crate::index::of(vault).touched([quiz.clone()]);
    scanned(d, view, scans, cx).await;
    let kinds = look(view, cx, |p, _| {
        p.library_for_test()
            .lessons
            .iter()
            .find_map(|l| l.tests.iter().find(|t| t.title == "Quiz Types"))
            .map(|t| t.questions.iter().map(|q| q.kind.id().to_owned()).collect::<Vec<_>>())
    });
    d.ok(
        "a test with one question of each type is read",
        kinds.as_deref() == Some(&["multiple-choice".to_owned(), "free-response".to_owned(), "code".to_owned()][..]),
        format!("{kinds:?}"),
    );

    // 1. Multiple choice, and thoughts typed into the embedded note editor.
    with(d, view, cx, |p, window, cx| p.start_test(&quiz, window, cx));
    d.frames(200, cx).await;
    d.key(18, "1", 0);
    let chosen = d.until(3000, cx, |_| read(vault, &quiz).contains("- chosen: 1\n- correct: yes")).await.is_some();
    d.ok("multiple choice is answered with a key, as before", chosen, read(vault, &quiz));
    let focused = with(d, view, cx, |p, window, cx| p.focus_box_for_test("thoughts", window, cx)).unwrap_or(false);
    d.frames(60, cx).await;
    d.type_text("picked the first");
    d.frames(100, cx).await;
    let typed = look(view, cx, |p, cx| p.boxes_for_test(cx)).map(|b| b.0);
    d.ok(
        "the thoughts box is the note editor, and takes typing",
        focused && typed.as_deref() == Some("picked the first"),
        format!("{typed:?}"),
    );
    d.shot("question-thoughts", None, cx).await;
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    d.key(124, "\u{F703}", 0);
    d.frames(150, cx).await;
    let thoughts = d.until(3000, cx, |_| read(vault, &quiz).contains("#### Thoughts\n\npicked the first")).await.is_some();
    d.ok("leaving the question writes its thoughts under #### Thoughts", thoughts, read(vault, &quiz));

    // 2. Free response, timed: the clock goes over, and the answer is still taken.
    let clock = look(view, cx, |p, _| p.clock_for_test());
    d.ok(
        "a timed question shows its clock, counting down from its time",
        clock.is_some_and(|(time, spent)| time == 60 && spent < 5),
        format!("{clock:?}"),
    );
    with(d, view, cx, |p, _, cx| {
        p.spend_for_test(75);
        cx.notify();
    });
    d.frames(100, cx).await;
    let clock = look(view, cx, |p, _| p.clock_for_test());
    d.shot("question-clock-over", None, cx).await;
    let focused = with(d, view, cx, |p, window, cx| p.focus_box_for_test("answer", window, cx)).unwrap_or(false);
    d.frames(60, cx).await;
    d.type_text("The skill applies it");
    d.frames(100, cx).await;
    let written = look(view, cx, |p, cx| p.boxes_for_test(cx)).and_then(|b| b.1);
    d.ok(
        "past its time the clock counts the time over, and the answer box (the note editor) still takes typing",
        focused && clock.is_some_and(|(time, spent)| spent > time) && written.as_deref() == Some("The skill applies it"),
        format!("{clock:?} {written:?}"),
    );
    d.shot("question-free-response", None, cx).await;
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    d.key(124, "\u{F703}", 0);
    d.frames(150, cx).await;
    let note = read(vault, &quiz);
    let kept = note.contains("#### Answer\n\nThe skill applies it") && note.contains("- over: ");
    d.ok("leaving the free response writes it, with the time over", kept, &note);
    // Cleared and left: written as no answer (its time and thoughts kept); then answered again.
    with(d, view, cx, |p, window, cx| p.go_to_question(1, window, cx));
    d.frames(60, cx).await;
    with(d, view, cx, |p, window, cx| p.focus_box_for_test("answer", window, cx));
    d.frames(30, cx).await;
    d.key(0, "a", mac::CMD);
    d.key(51, "\u{7f}", 0);
    d.frames(30, cx).await;
    with(d, view, cx, |p, window, cx| p.go_to_question(2, window, cx));
    let cleared = d.until(3000, cx, |_| !read(vault, &quiz).contains("The skill applies it")).await.is_some();
    let unanswered = look(view, cx, |p, cx| p.unanswered(cx));
    d.ok("clearing a written answer and leaving removes the saved one; the question counts as unanswered again (beside the code question, not submitted yet)", cleared && unanswered == 2, format!("{unanswered:?} {}", read(vault, &quiz)));
    with(d, view, cx, |p, window, cx| p.go_to_question(1, window, cx));
    d.frames(60, cx).await;
    with(d, view, cx, |p, window, cx| p.focus_box_for_test("answer", window, cx));
    d.frames(30, cx).await;
    d.type_text("The skill applies it");
    d.frames(30, cx).await;
    with(d, view, cx, |p, window, cx| p.go_to_question(2, window, cx));
    let again = d.until(3000, cx, |_| read(vault, &quiz).contains("#### Answer\n\nThe skill applies it")).await.is_some();
    d.ok("written again, it is saved again", again, read(vault, &quiz));

    // 3. Code: the file made from its starter, in the plain code editor; the check only on submit.
    let file = vault.join(format!("{folder}/Exercises/Types/add.py"));
    let opened = d.until(3000, cx, |cx| look(view, cx, |p, cx| p.boxes_for_test(cx)).is_some_and(|b| b.2.is_some())).await.is_some();
    let starter = std::fs::read_to_string(&file).unwrap_or_default();
    let plain = look(view, cx, |p, cx| p.code_is_plain_for_test(cx));
    d.ok(
        "a code question's file is made from its starter, in the lesson's folder, and opens in the plain code editor",
        opened && starter == "def add(a, b):\n    return 0\n" && plain == Some(true) && runs() == 0,
        format!("{starter:?} plain {plain:?}, {} check runs", runs()),
    );
    d.shot("question-code", None, cx).await;
    // Thoughts before submitting are kept on leaving, the question still unanswered.
    with(d, view, cx, |p, window, cx| p.focus_box_for_test("thoughts", window, cx));
    d.frames(30, cx).await;
    d.type_text("start from the starter");
    d.frames(30, cx).await;
    with(d, view, cx, |p, window, cx| p.go_to_question(1, window, cx));
    let kept = d.until(3000, cx, |_| read(vault, &quiz).contains("#### Thoughts\n\nstart from the starter")).await.is_some();
    let unanswered = look(view, cx, |p, cx| p.unanswered(cx));
    d.ok(
        "a code question's thoughts are written on leaving it before it's submitted; it stays unanswered",
        kept && unanswered == 1 && runs() == 0,
        format!("{unanswered:?} {}", read(vault, &quiz)),
    );
    with(d, view, cx, |p, window, cx| p.go_to_question(2, window, cx));
    d.frames(60, cx).await;
    // Open in Code: a tab beside the test whose editor has no language
    // features and starts no language server; a Code tab opened the usual
    // way on the same file still has them (the setting is that tab's only).
    let before = d.active(cx).0;
    with(d, view, cx, |p, _, cx| p.open_question_file(cx));
    let opened = d.until(3000, cx, |cx| d.active(cx).1 == "code").await.is_some();
    let learn_tab = d.active(cx).0;
    // The tab right after Learn's, in its group (no split).
    let placed = d.read(cx, |w, _| {
        let (_, views) = w.group_tabs(&before)?;
        let (learn, code) = (views.iter().position(|v| *v == before)?, views.iter().position(|v| *v == learn_tab)?);
        Some(code == learn + 1)
    });
    let quiet = d.read(cx, |w, cx| {
        let pane = w.pane(&learn_tab)?;
        let code = w.code(&learn_tab)?;
        let (editor, document) = (code.read(cx).editor()?, code.read(cx).document()?);
        Some((
            pane.state.get("language").and_then(serde_json::Value::as_bool),
            editor.read(cx).is_plain(),
            document.read(cx).has_language(),
            document.read(cx).mode == crate::code::document::Mode::Full,
        ))
    });
    let colored = look(view, cx, |p, cx| p.code_for_test(cx).is_some_and(|(document, _)| document.read(cx).colors_for_test()));
    let path = look(view, cx, |p, cx| p.code_for_test(cx).map(|(document, _)| document.read(cx).path.clone())).unwrap_or_default();
    let usual = d
        .act(cx, |w, window, cx| w.open_code(&path, None, crate::host::LinkOptions { keep: true, ..Default::default() }, false, window, cx))
        .flatten();
    d.frames(30, cx).await;
    let usual_on =
        usual.as_ref().and_then(|id| d.read(cx, |w, cx| w.code(id).and_then(|c| c.read(cx).editor()).map(|e| !e.read(cx).is_plain())));
    let other = usual.as_ref().is_some_and(|id| *id != learn_tab);
    d.ok(
        "Open in Code opens the question's file as the tab right after Learn's, in its group, with language features off and no language server; a usual Code tab on it keeps them; the test's editor has colours",
        opened && placed == Some(true) && learn_tab != before && quiet == Some((Some(false), true, false, true)) && other && usual_on == Some(true) && colored,
        format!("opened {opened}, after Learn's tab {placed:?}, quiet {quiet:?}, usual {usual:?} on {usual_on:?}, colours {colored}"),
    );
    d.act(cx, |w, window, cx| {
        if let Some(usual) = &usual {
            w.close(usual, window, cx);
        }
        w.close(&learn_tab, window, cx);
    });
    d.frames(30, cx).await;
    // A Code pane on the same file shares the test's document, and so the
    // file's text CRDT (`crate::text_files`): an edit in either is in the
    // other at once, with no banner; the test's editor stays plain.
    let joined = with(d, view, cx, |p, _, cx| {
        let (document, _) = p.code_for_test(cx)?;
        let (vault, path) = (document.read(cx).vault.clone(), document.read(cx).path.clone());
        let code = crate::code::service::document(&vault, &path, cx).ok()?;
        let same = code == document;
        let full = code.read(cx).mode == crate::code::document::Mode::Full;
        code.update(cx, |doc, cx| {
            doc.apply(
                vec![code_lsp::Patch { start: 0, end: 0, text: "# from Code\n".into() }],
                crate::text_files::StepEdit::plain(vec![text_crdt::Edit { start: 0, end: 0, text: "# from Code\n".into() }]),
                None,
                cx,
            )
        });
        let crdt = crate::text_files::TextFile::find(&code.read(cx).absolute, cx)
            .is_some_and(|file| file.read(cx).text().starts_with("# from Code\n"));
        Some((code, same && crdt, full))
    })
    .flatten();
    d.frames(20, cx).await;
    let shown = look(view, cx, |p, cx| p.code_for_test(cx).map(|(_, text)| text.starts_with("# from Code\n")));
    let shared = joined.map(|(code, same, full)| {
        let after = with(d, view, cx, |p, _, cx| {
            let conflict = code.read(cx).unreadable.is_some();
            code.update(cx, |doc, cx| {
                doc.apply(
                    vec![code_lsp::Patch { start: 0, end: "# from Code\n".len(), text: String::new() }],
                    crate::text_files::StepEdit::plain(vec![text_crdt::Edit { start: 0, end: "# from Code\n".len(), text: String::new() }]),
                    None,
                    cx,
                )
            });
            (conflict, p.code_is_plain_for_test(cx))
        });
        (same, full, shown, after)
    });
    d.frames(20, cx).await;
    d.ok("a Code pane on the question's file gets the same document (now with its server and colours): its edits are in the file's shared text CRDT and show in the test's editor at once, no banner, the test's editor still plain", shared == Some((true, true, Some(true), Some((false, Some(true))))), format!("{shared:?}"));
    with(d, view, cx, |p, _, cx| p.submit_code(cx));
    let failed = d.until(5000, cx, |_| read(vault, &quiz).contains("- check: fail · exit 1")).await.is_some();
    let note = read(vault, &quiz);
    d.ok(
        "Submit runs the check from the file's folder and records its exit status and output",
        failed
            && note.contains("#### Check output")
            && note.contains("FAIL add: expected a + b")
            && note.contains("return 0")
            && runs() == 1,
        &note,
    );
    let focused = with(d, view, cx, |p, window, cx| p.focus_box_for_test("code", window, cx)).unwrap_or(false);
    d.frames(60, cx).await;
    d.key(0, "a", mac::CMD);
    d.type_text("def add(a, b): return a + b");
    let saved = d.until(5000, cx, |_| std::fs::read_to_string(&file).unwrap_or_default().contains("return a + b")).await.is_some();
    let code = look(view, cx, |p, cx| p.boxes_for_test(cx)).and_then(|b| b.2);
    d.ok(
        "typing in the embedded editor edits the file (autosaved), and never runs the check",
        focused && saved && runs() == 1,
        format!(
            "focused {focused}, saved {saved}, box {code:?}, file {:?}, {} runs",
            std::fs::read_to_string(&file).unwrap_or_default(),
            runs()
        ),
    );
    d.shot("question-code-edited", None, cx).await;
    with(d, view, cx, |p, _, cx| p.submit_code(cx));
    let passed = d.until(5000, cx, |_| read(vault, &quiz).contains("- check: pass")).await.is_some();
    let note = read(vault, &quiz);
    d.ok(
        "submitting again snapshots the new code, and its check passes",
        passed && note.contains("return a + b") && note.matches("### Response").count() == 3 && runs() == 2,
        &note,
    );

    // Finished: multiple choice graded, the rest waiting; the tutor is told.
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    d.frames(60, cx).await;
    d.key(36, "\r", 0);
    let waiting = d
        .until(3000, cx, |_| read(vault, &quiz).contains("status: grading") || read(vault, &quiz).contains("status: \"grading\""))
        .await
        .is_some();
    let run = look(view, cx, |p, _| p.test_for_test());
    let grading = look(view, cx, |p, _| {
        p.library_for_test()
            .lessons
            .iter()
            .find_map(|l| l.tests.iter().find(|t| t.title == "Quiz Types"))
            .map(|t| (t.is_grading(), t.waiting()))
    });
    d.ok(
        "finishing with written and code answers leaves the test waiting for their grades",
        waiting && run.as_ref().is_some_and(|r| r.3 && r.4) && grading == Some((true, vec![1, 2])),
        format!("{run:?} {grading:?}"),
    );
    d.shot("test-waiting", None, cx).await;
    let told = d.until(10_000, cx, |_| std::fs::read_to_string(log).unwrap_or_default().contains("test_finished")).await.is_some();
    d.ok("the tutor is told which answers wait (test_finished)", told, "");

    // The learner grades the free response; the tutor grades the code, and that last grade scores it.
    with(d, view, cx, |p, _, cx| p.self_grade(1, 0.5, cx));
    let graded = d.until(3000, cx, |_| read(vault, &quiz).contains("- grade: 0.5\n- graded: self")).await.is_some();
    let still = look(view, cx, |p, _| {
        p.library_for_test().lessons.iter().find_map(|l| l.tests.iter().find(|t| t.title == "Quiz Types")).map(|t| t.is_grading())
    });
    d.ok("Grade it myself records a self grade; the test still waits for the code's", graded && still == Some(true), read(vault, &quiz));
    let skip = logged(log, "tool-result").len();
    let grades = serde_json::json!({ "test": "Quiz Types", "grades": [{ "question": 3, "grade": 1, "feedback": "Right: it returns `a + b`. What would `add('a', 'b')` give?" }] });
    send(d, vault, tutor, &format!("TOOL grade_answers {grades}"), cx).await;
    let result = tool_result(d, log, skip, "grade_answers", "Graded", cx).await;
    let text = result.as_ref().and_then(|v| v["text"].as_str()).unwrap_or("").to_owned();
    let lesson_log = folder.to_owned();
    let scored = d
        .until(5000, cx, |cx| {
            look(view, cx, |p, _| {
                p.library_for_test()
                    .lessons
                    .iter()
                    .find_map(|l| l.tests.iter().find(|t| t.title == "Quiz Types"))
                    .is_some_and(|t| t.status == learn::test_atom::Status::Taken)
            })
        })
        .await
        .is_some();
    let score = look(view, cx, |p, _| {
        p.library_for_test().lessons.iter().find_map(|l| l.tests.iter().find(|t| t.title == "Quiz Types")).and_then(|t| t.score)
    });
    let lines = review_log(vault, &lesson_log).lines().filter(|l| l.contains("[[Quiz Types]]")).count();
    // 2·1 + 3·0.5 + 4·1 of 9.
    d.ok(
        "grade_answers through the tutor scores the test once its last grade lands, recorded once",
        text.contains("scored") && scored && score.is_some_and(|s| (s - 7.5 / 9.).abs() < 1e-3) && lines == 1,
        format!("{text} / {score:?} / {lines} log lines"),
    );
    d.frames(200, cx).await;
    let shown = look(view, cx, |p, _| p.results_for_test());
    d.shot("test-graded", None, cx).await;
    d.ok("the results show each skill's rating once the tutor's grade arrives", shown == Some(1), format!("{shown:?}"));
    // The tutor's grade replaces the learner's own, but a scored test keeps its score.
    let skip = logged(log, "tool-result").len();
    let grades =
        serde_json::json!({ "test": "Quiz Types", "grades": [{ "question": 2, "grade": 1, "feedback": "Yes: the skill applies it." }] });
    send(d, vault, tutor, &format!("TOOL grade_answers {grades}"), cx).await;
    let result = tool_result(d, log, skip, "grade_answers", "Graded", cx).await;
    let text = result.as_ref().and_then(|v| v["text"].as_str()).unwrap_or("").to_owned();
    let replaced = d
        .until(3000, cx, |_| read(vault, &quiz).contains("- grade: 1\n- graded: tutor\n\n#### Answer\n\nThe skill applies it"))
        .await
        .is_some();
    let lines = review_log(vault, &lesson_log).lines().filter(|l| l.contains("[[Quiz Types]]")).count();
    d.ok(
        "a later tutor grade replaces the self grade, and the recorded score stands",
        text.contains("score stands") && replaced && lines == 1,
        format!("{text} / {lines} log lines"),
    );
    // read_results shows it all.
    let skip = logged(log, "tool-result").len();
    send(d, vault, tutor, &format!("TOOL read_results {}", serde_json::json!({ "test": "Quiz Types" })), cx).await;
    let result = tool_result(d, log, skip, "read_results", "Quiz Types", cx).await;
    let text = result.as_ref().and_then(|v| v["text"].as_str()).unwrap_or("").to_owned();
    d.ok(
        "read_results shows answers, check output, grades, feedback and thoughts",
        [
            "Learner's answer:",
            "Check output:",
            "grade 1 (tutor)",
            "Feedback: Right",
            "Thoughts: picked the first",
            "Rubric:",
            "s over its time",
        ]
        .iter()
        .all(|t| text.contains(t)),
        &text,
    );
    with(d, view, cx, |p, _, cx| p.end_test(cx));
    d.frames(60, cx).await;
}

/// The fake Claude's log lines of one type, as JSON.
fn logged(log: &Path, kind: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["type"] == kind)
        .collect()
}

/// Sends `text` to a Learn chat once its reply under way has ended, as the
/// learner would.
async fn send(d: &Driver, vault: &Path, chat: &str, text: &str, cx: &mut AsyncApp) {
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, chat, cx)) == Some(false)).await;
    d.frames(30, cx).await;
    cx.update(|cx| {
        if let Some(hub) = crate::chat::hub_in(vault, crate::chat::Space::Learn, cx) {
            hub.update(cx, |hub, cx| {
                hub.command(
                    chat_model::Command::Send {
                        thread: chat.to_owned(),
                        client_id: format!("check-{}", uuid::Uuid::new_v4()),
                        text: text.to_owned(),
                        context: Vec::new(),
                        workspace: None,
                    },
                    cx,
                );
            });
        }
    });
}

/// The tool results logged after the first `skip`, once there are `n` more.
async fn results(d: &Driver, log: &Path, skip: usize, n: usize, cx: &mut AsyncApp) -> Vec<serde_json::Value> {
    d.until(20_000, cx, |_| logged(log, "tool-result").len() >= skip + n).await;
    logged(log, "tool-result").into_iter().skip(skip).collect()
}

/// The first result of `tool` mentioning `about`, logged after the first
/// `skip` results (an earlier call's result can be logged late).
async fn tool_result(d: &Driver, log: &Path, skip: usize, tool: &str, about: &str, cx: &mut AsyncApp) -> Option<serde_json::Value> {
    let find = || {
        logged(log, "tool-result")
            .into_iter()
            .skip(skip)
            .find(|v| v["tool"] == tool && v["text"].as_str().is_some_and(|t| t.contains(about)))
    };
    d.until(20_000, cx, |_| find().is_some()).await;
    find()
}

/// The lesson pipeline (docs/learn-pipeline.md): a new lesson's tutor in
/// The tutor's `@` menu is the Chat applet's: the workspace's open tabs
/// before the vault's files, in the Chat applet's order (web pages, then
/// terminals, then open files most recently viewed first, the tab the
/// learner is on moved to the top). Learn once made its chat panes without
/// the workspace, so the menu listed only the vault's files.
async fn tutor_mentions(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, note: &str, cx: &mut AsyncApp) {
    use crate::workspace::CurrentTab;
    let layout = d.read(cx, |ws, _| ws.layout_for_test());
    let own = d.read(cx, |ws, _| ws.first_of_kind("learn"));
    let path = vault.join(note);
    let opened = d
        .act(cx, |ws, window, cx| {
            ws.open_note(&path, own.as_deref(), crate::host::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
        })
        .flatten();
    d.frames(100, cx).await;
    if let Some(own) = &own {
        d.act(cx, |ws, window, cx| ws.activate(own, true, window, cx));
        d.frames(100, cx).await;
    }
    with(d, view, cx, |p, window, cx| {
        if let Some(chat) = p.tutor_chat_for_test() {
            chat.update(cx, |chat, cx| chat.focus(window, cx));
        }
    });
    d.frames(20, cx).await;
    d.type_text("@");
    // The open tabs' rows as the Chat applet orders them, from the workspace.
    let expected: Vec<String> = d.read(cx, |ws, cx| {
        let sources = ws.chat_mention_sources(cx);
        let mut rows: Vec<(Option<CurrentTab>, String)> =
            sources.pages.iter().map(|p| (Some(CurrentTab::Page(p.tab.clone())), format!("web:{}", p.url))).collect();
        rows.extend(sources.terminals.iter().map(|(id, title)| (Some(CurrentTab::Terminal(id.clone())), format!("terminal:{title}"))));
        rows.extend(sources.open.iter().map(|path| (Some(CurrentTab::File(path.clone())), path.clone())));
        if let Some(at) = rows.iter().position(|(tab, _)| tab.is_some() && *tab == sources.current) {
            let row = rows.remove(at);
            rows.insert(0, row);
        }
        rows.into_iter().map(|(_, row)| row).collect()
    });
    let rows = |cx: &mut AsyncApp| look(view, cx, |p, cx| p.tutor_chat_for_test().and_then(|chat| chat.read(cx).menu_rows()));
    d.until(5000, cx, |cx| rows(cx).is_some_and(|r| r.starts_with(&expected) && r.len() > expected.len())).await;
    let shown = rows(cx).unwrap_or_default();
    d.ok(
        "the tutor's @ menu is the Chat applet's: the open tabs first, in its order, then the vault's files",
        opened.is_some() && expected.iter().any(|r| r == note) && shown.starts_with(&expected) && shown.len() > expected.len(),
        format!("expected {expected:?}, shown {:?}", shown.iter().take(expected.len() + 2).collect::<Vec<_>>()),
    );
    d.shot("tutor-mention-menu", None, cx).await;
    d.key(53, "\u{1b}", 0);
    with(d, view, cx, |p, _, cx| {
        if let Some(chat) = p.tutor_chat_for_test() {
            chat.update(cx, |chat, cx| chat.set_composer_text_for_test(String::new(), cx));
        }
    });
    if let Some(opened) = opened {
        d.act(cx, |ws, window, cx| ws.close(&opened, window, cx));
        d.frames(100, cx).await;
    }
    d.act(cx, |ws, window, cx| ws.restore_layout_for_test(layout, window, cx));
    d.frames(100, cx).await;
    if let Some(own) = own {
        d.act(cx, |ws, window, cx| ws.activate(&own, true, window, cx));
        d.frames(100, cx).await;
    }
}

/// Learn's own chat store with its role, the tutor popup, and the Learn
/// tools called through the fake Claude as the tutor and an agent call them.
async fn pipeline(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, log: &Path, cx: &mut AsyncApp) {
    with(d, view, cx, |p, window, cx| p.start_new_lesson(window, cx));
    d.frames(200, cx).await;
    d.type_text("Pipeline check lesson");
    d.frames(150, cx).await;
    let scans = look(view, cx, |p, _| p.scans);
    with(d, view, cx, |p, _, cx| p.create_lesson(cx));
    scanned(d, view, scans, cx).await;
    let title = "Pipeline check lesson";
    let lesson_path = format!("Learning/{title}/{title}.md");
    let note = read(vault, &lesson_path);
    let tutor = look(view, cx, |p, _| {
        p.library_for_test().lessons.iter().find(|l| l.lesson.path == lesson_path).and_then(|l| l.lesson.tutor.clone())
    });
    d.ok(
        "a new lesson starts its tutor and records it, with its model and stage",
        tutor.is_some() && note.contains("tutor: ") && note.contains("stage: goal") && note.contains("provider: "),
        &note,
    );
    let Some(tutor) = tutor else { return };
    let (in_learn, in_chat, role) = cx.update(|cx| {
        let learn = crate::chat::hub_in(vault, crate::chat::Space::Learn, cx);
        let chat = crate::chat::hub(vault, cx);
        let role = learn.as_ref().and_then(|h| h.read(cx).service.engine().thread(&tutor).and_then(|t| t.record.meta.role()));
        (learn.is_some_and(|h| h.read(cx).service.has_thread(&tutor)), chat.is_some_and(|h| h.read(cx).service.has_thread(&tutor)), role)
    });
    d.ok(
        "the tutor is in Learn's own store, with its role, and not among the Chat applet's chats",
        in_learn && !in_chat && role.as_deref() == Some("tutor"),
        format!("learn {in_learn}, chat {in_chat}, role {role:?}"),
    );
    d.frames(300, cx).await;
    let (open, shown) = look(view, cx, |p, _| p.tutor_for_test());
    d.ok("the tutor popup opens on the tutor's chat", open && shown.as_deref() == Some(tutor.as_str()), format!("{open} {shown:?}"));
    let idle = d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &tutor, cx)) == Some(false)).await.is_some();
    d.shot("tutor-popup", None, cx).await;
    tutor_mentions(d, view, vault, &lesson_path, cx).await;
    // Hovered, the stage header lists every stage of the making.
    // Through the window, not inside a workspace update: the workspace's own
    // hover listeners (tabs, dividers, focus following the pointer) update it.
    let hover = |at: Point<Pixels>| {
        move |window: &mut Window, cx: &mut App| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                cx,
            )
        }
    };
    d.with_window(cx, hover(point(px(720.), px(262.))));
    d.frames(5, cx).await;
    d.with_window(cx, hover(point(px(722.), px(263.))));
    // A tooltip waits half a second of real time.
    d.until(1200, cx, |_| false).await;
    d.frames(10, cx).await;
    d.shot("tutor-stages", None, cx).await;
    d.with_window(cx, hover(point(px(200.), px(800.))));
    d.frames(20, cx).await;
    let launches = logged(log, "launch");
    let launched =
        launches.iter().any(|l| l["args"].to_string().contains("# Role: the tutor") && l["args"].to_string().contains("Learn: a lesson"));
    d.ok(
        "the tutor's session carries the tutor's instructions, after the standing ones",
        idle && launched,
        format!("idle {idle}, {} launches", launches.len()),
    );
    let first = std::fs::read_to_string(log).unwrap_or_default().contains("lesson_started");
    d.ok("the app's first message tells the tutor the lesson started", first, "");
    let named = cx.update(|cx| crate::chat::chat_title(vault, &tutor, cx));
    // A chat the tutor started reports back as a `wake:` message; Learn's chats show it as a notice without its text.
    let wake =
        chat_model::delegation::wake_text("c1", "Requiz: Index tensors", chat_model::types::SubagentStatus::Completed, Some("Answer: (a)"));
    let report = crate::chat::pane::agent_report("wake:c1:t1", &wake);
    d.ok(
        "a started chat's report is recognised (title and status) so Learn's chats hide its text",
        report == Some(("Requiz: Index tensors".into(), "completed".into())) && crate::chat::pane::agent_report("m1", &wake).is_none(),
        format!("{report:?}"),
    );
    d.ok(
        "the tutor's chat is titled for its lesson, and the app's message is a notice",
        named.as_deref() == Some(&*format!("Tutor · {title}"))
            && crate::chat::pane::app_event(&crate::learn::agents::first_message(
                &learn::lesson::Lesson::parse(&lesson_path, &read(vault, &lesson_path)).unwrap_or_default(),
            ))
            .is_some_and(|(l, s)| l == "Lesson started" && s.as_deref() == Some(title)),
        format!("{named:?}"),
    );

    // The tutor's tools: the lesson, its stage, an atom, a pool, a test.
    let skip = logged(log, "tool-result").len();
    let atoms =
        serde_json::json!({ "atoms": [{ "kind": "skill", "title": "Check skill", "bloom": "apply", "description": "Apply the check." }] });
    let deck = serde_json::json!({ "deck": "Check memories", "requires": ["Check skill"], "cards": [{ "heading": "Check fact", "fields": { "question": "What is checked?", "answer": "Everything." } }] });
    let questions = "## Q\n\n- type: multiple-choice\n- bloom: apply\n- difficulty: 2\n- source: \"https://example.com/book#ex-1\"\n- provenance: textbook\n\nWhat does the check apply?\n\n- [x] The check\n- [ ] Nothing ← misconception: nothing is checked\n- [ ] Everything ← misconception: too broad\n\n### Solution\n\n1. Read the skill.\n\n### Explanation\n\nThe skill applies the check.\n";
    let pool = serde_json::json!({ "objective": "Check skill", "questions": questions });
    let message = format!(
        "TOOL lesson_status {{}} TOOL set_stage {} TOOL write_atoms {} TOOL add_pool_questions {} TOOL write_test {} TOOL write_deck {} TOOL write_deck {} TOOL write_atoms {}",
        serde_json::json!({ "stage": "research", "summary": "Finding sources." }),
        atoms,
        pool,
        serde_json::json!({ "questions": ["Check skill#Q1"] }),
        serde_json::json!({ "deck": "Loose", "cards": [{ "heading": "Loose fact", "fields": { "question": "Whose is it?", "answer": "No skill's." } }] }),
        deck,
        serde_json::json!({ "atoms": [{ "kind": "memory", "title": "Old-style fact", "question": "Q?", "answer": "A.", "requires": ["Check skill"] }] })
    );
    send(d, vault, &tutor, &message, cx).await;
    let r = results(d, log, skip, 8, cx).await;
    let text = |i: usize| r.get(i).map(|v| v["text"].as_str().unwrap_or("").to_owned()).unwrap_or_default();
    let failed = |i: usize| r.get(i).is_some_and(|v| v["isError"] == true);
    d.ok(
        "lesson_status reads the tutor's own lesson",
        text(0).contains(&format!("Lesson: [[Learning/{title}/{title}|{title}]]")) && !failed(0),
        text(0),
    );
    d.until(3000, cx, |_| {
        read(vault, &lesson_path).contains("stage: research") || read(vault, &lesson_path).contains("stage: \"research\"")
    })
    .await;
    let note = read(vault, &lesson_path);
    d.ok(
        "set_stage moves the lesson's stage",
        (note.contains("stage: research") || note.contains("stage: \"research\"")) && note.contains("Finding sources."),
        &note,
    );
    let skill = read(vault, &format!("Learning/{title}/Atoms/Skills/Check skill.md"));
    let fact = read(vault, &format!("Learning/{title}/Atoms/Decks/Check memories.md"));
    d.ok(
        "write_atoms writes a skill into Atoms/ and the sequence",
        skill.contains("bloom: apply") && skill.contains("Apply the check.") && read(vault, &lesson_path).contains("[[Check skill]]"),
        format!("{} / {}", text(2), skill),
    );
    d.ok(
        "write_deck writes a deck of cards into Atoms/Decks, its skill in `requires`",
        !failed(6)
            && fact.contains("type: memory-deck")
            && fact.contains("## Check fact")
            && fact.contains("What is checked?")
            && fact.contains("[[Check skill]]"),
        format!("{} / {fact}", text(6)),
    );
    d.ok(
        "write_atoms sends a new memory to write_deck",
        failed(7) && text(7).contains("write_deck") && !vault.join(format!("Learning/{title}/Atoms/Memory/Old-style fact.md")).exists(),
        text(7),
    );
    let pool_path = format!("Learning/{title}/Research/Questions/Check skill.md");
    d.ok(
        "add_pool_questions adds a question to the objective's pool",
        text(3).contains("Q1") && read(vault, &pool_path).contains("## Q1"),
        text(3),
    );
    d.ok("write_test refuses a question that isn't verified", failed(4) && text(4).contains("isn't verified"), text(4));
    d.ok(
        "write_deck refuses a card with no skill in `requires`",
        failed(5) && text(5).contains("needs its skill") && !vault.join(format!("Learning/{title}/Atoms/Decks/Loose.md")).exists(),
        text(5),
    );
    // Limits, set by the tutor when the learner asks, with the reason in the lesson's log;
    // lesson_status sums up memory by state and review, never listing every card.
    let skip = logged(log, "tool-result").len();
    let limits = serde_json::json!({ "new_per_day": 15, "review_limits": [{ "review": "recall", "new_per_day": 5 }], "reason": "The learner asked for 15 new cards a day." });
    send(
        d,
        vault,
        &tutor,
        &format!("TOOL set_limits {limits} TOOL set_limits {} TOOL lesson_status {{}}", serde_json::json!({ "new_per_day": 15 })),
        cx,
    )
    .await;
    let r = results(d, log, skip, 3, cx).await;
    let text = |i: usize| r.get(i).map(|v| v["text"].as_str().unwrap_or("").to_owned()).unwrap_or_default();
    let note = read(vault, &lesson_path);
    let lesson_log = review_log(vault, &format!("Learning/{title}"));
    d.ok(
        "set_limits sets the lesson's limits as the tutor's, the reason in the lesson's log",
        r.first().is_some_and(|v| v["isError"] != true)
            && note.contains("new_per_day: 15")
            && note.contains("set_by: { new_per_day: tutor, review_limits: tutor }")
            && lesson_log.contains("settings · new_per_day 15; recall: 5 new a day")
            && lesson_log.contains("The learner asked for 15 new cards a day."),
        format!("{} / {lesson_log}", text(0)),
    );
    d.ok("set_limits needs a reason", r.get(1).is_some_and(|v| v["isError"] == true) && text(1).contains("reason"), text(1));
    d.ok(
        "lesson_status shows the limits and who set them, and memory as counts",
        text(2).contains("Limits: 15 new (set by the tutor)")
            && text(2).contains("- review recall: 5 new")
            && text(2).contains("Memory: 1 card in 1 deck")
            && text(2).contains("by state:")
            && !text(2).contains("- [[Check fact]]"),
        text(2),
    );
    // Verified (as the verifier marks it), then written into a quiz.
    let verified = read(vault, &pool_path).replace("- provenance: textbook", "- provenance: textbook\n- verified: 2026-10-29");
    let _ = std::fs::write(vault.join(&pool_path), verified);
    let skip = logged(log, "tool-result").len();
    send(d, vault, &tutor, &format!("TOOL write_test {}", serde_json::json!({ "questions": ["Check skill#Q1"] })), cx).await;
    let r = results(d, log, skip, 1, cx).await;
    let quiz = read(vault, &format!("Learning/{title}/Atoms/Quizzes/Quiz Check skill.md"));
    d.ok(
        "write_test writes a quiz from verified pool questions, keeping its source and dropping the pool's fields",
        r.first().is_some_and(|v| v["isError"] != true)
            && quiz.contains("type: test-atom")
            && quiz.contains("- source:")
            && quiz.contains("- pool:")
            && !quiz.contains("provenance")
            && read(vault, &pool_path).contains("- used:"),
        &quiz,
    );

    // The quiz shows each question's source, hides the misconceptions, and keeps its solution for the review.
    with(d, view, cx, |p, _, cx| p.scan(cx));
    d.frames(200, cx).await;
    let parsed = look(view, cx, |p, _| {
        p.library_for_test()
            .lessons
            .iter()
            .find(|l| l.lesson.path == lesson_path)
            .and_then(|l| l.tests.iter().find(|t| t.title == "Quiz Check skill").map(|t| t.questions[0].clone()))
    });
    let shown_ok = parsed.as_ref().is_some_and(|q| {
        q.source.as_deref() == Some("https://example.com/book#ex-1")
            && q.solution == "1. Read the skill."
            && matches!(&q.kind, learn::question::Kind::MultipleChoice { options, .. } if options.iter().all(|o| !o.contains('←')))
            && q.misconceptions[1].as_deref() == Some("nothing is checked")
    });
    d.ok("a quiz question keeps its source and solution, and its options don't show the misconceptions", shown_ok, format!("{parsed:?}"));
    question_types(d, view, vault, log, &tutor, title, cx).await;
    crate::checks::learn::check_course::run(d, vault, log, &tutor, cx).await;
    crate::checks::learn::check_lists::run(d, vault, log, &tutor, cx).await;
    crate::checks::learn::check_japanese::run(d, view, vault, log, &tutor, cx).await;
    crate::checks::learn::check_audio::run(d, view, vault, cx).await;
    // An agent: started by the tutor with its role; it can't start agents itself.
    let skip = logged(log, "tool-result").len();
    send(
        d,
        vault,
        &tutor,
        &format!("TOOL start_agent {}", serde_json::json!({ "role": "researcher", "task": "Find the sources for the check." })),
        cx,
    )
    .await;
    results(d, log, skip, 1, cx).await;
    let find_agent = |cx: &mut AsyncApp| -> Option<String> {
        cx.update(|cx| {
            let hub = crate::chat::hub_in(vault, crate::chat::Space::Learn, cx)?;
            let engine = hub.read(cx).service.engine();
            let agents: Vec<String> = engine.thread(&tutor)?.record.meta.subagents.iter().filter_map(|a| a.child.clone()).collect();
            agents.into_iter().find(|c| engine.thread(c).is_some_and(|t| t.record.meta.role().as_deref() == Some("researcher")))
        })
    };
    d.until(10_000, cx, |cx| find_agent(cx).is_some()).await;
    let agent = find_agent(cx);
    d.ok("start_agent starts the researcher as the tutor's agent, in Learn's store", agent.is_some(), format!("{agent:?}"));
    let researched = d
        .until(10_000, cx, |_| logged(log, "launch").iter().any(|l| l["args"].to_string().contains("# Role: the researcher")))
        .await
        .is_some();
    d.ok("the researcher's session carries the researcher's instructions", researched, "");
    if let Some(agent) = agent {
        d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &agent, cx)) == Some(false)).await;
        let skip = logged(log, "tool-result").len();
        send(d, vault, &agent, &format!("TOOL start_agent {}", serde_json::json!({ "role": "explainer", "task": "x" })), cx).await;
        let r = results(d, log, skip, 1, cx).await;
        d.ok(
            "an agent can't start agents",
            r.first().is_some_and(|v| v["isError"] == true && v["text"].as_str().unwrap_or("").contains("Only the lesson's tutor")),
            format!("{r:?}"),
        );
        // Explainers are checked against the format before they're shown.
        let folder = vault.join(format!("Learning/{title}/Content"));
        let _ = std::fs::create_dir_all(&folder);
        let _ = std::fs::write(
            folder.join("Free skill.html"),
            "<html><body><h1>Free skill</h1><p style=\"color:red\">Free HTML.</p></body></html>",
        );
        let skip = logged(log, "tool-result").len();
        send(d, vault, &agent, &format!("TOOL check_explainer {}", serde_json::json!({ "file": "Free skill.html" })), cx).await;
        let r = tool_result(d, log, skip, "check_explainer", "Free skill.html", cx).await;
        d.ok(
            "check_explainer lists what a page outside the format lacks",
            r.as_ref().is_some_and(|v| v["text"].as_str().unwrap_or("").contains("must load the runtime")),
            format!("{r:?}"),
        );
        let page = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Format skill</title>\n<script src=\"explainer.js\"></script>\n<header><h1>Format skill</h1></header>\n<section id=\"one\"><h2>One</h2><p>See <a href=\"#fig-one\"></a>, after [[Free skill.html|the free page]] in [[{title}]].</p>\n<figure id=\"fig-one\"><script>figure(f => { f.graph({ nodes: [{ id: 'a', x: 80, y: 60, label: 'a' }], edges: [] }); });</script><figcaption>A node.</figcaption></figure>\n<quiz-link></quiz-link></section>\n";
        let page = page.replace("{title}", title);
        let _ = std::fs::write(folder.join("Format skill.html"), &page);
        let _ = std::fs::write(folder.join("Broken skill.html"), page.replace("[[Free skill.html|the free page]]", "[[No such note]]"));
        crate::index::of(vault)
            .touched([format!("Learning/{title}/Content/Free skill.html"), format!("Learning/{title}/Content/Format skill.html")]);
        let _ = std::fs::remove_file(folder.join(learn::explainer::RUNTIME_FILE));
        let skip = logged(log, "tool-result").len();
        send(d, vault, &agent, &format!("TOOL check_explainer {}", serde_json::json!({ "file": "Format skill.html" })), cx).await;
        let r = tool_result(d, log, skip, "check_explainer", "Format skill.html", cx).await;
        let reinstalled = folder.join(learn::explainer::RUNTIME_FILE).exists();
        d.ok("check_explainer passes a page in the format, its wiki links to a note and an explainer resolved, and puts the runtime beside it", reinstalled && r.as_ref().is_some_and(|v| v["text"].as_str().unwrap_or("").contains("no problems")), format!("{r:?}"));
        let skip = logged(log, "tool-result").len();
        send(d, vault, &agent, &format!("TOOL check_explainer {}", serde_json::json!({ "file": "Broken skill.html" })), cx).await;
        let r = tool_result(d, log, skip, "check_explainer", "Broken skill.html", cx).await;
        d.ok(
            "check_explainer lists a wiki link that matches no note",
            r.as_ref().is_some_and(|v| v["text"].as_str().unwrap_or("").contains("[[No such note]]: matches no note")),
            format!("{r:?}"),
        );
    }
    // Learn's chats have Learn's standing instructions, not the Chat applet's.
    let launches = logged(log, "launch");
    let tutor_launch =
        launches.iter().find(|l| l["args"].to_string().contains("# Role: the tutor")).map(|l| l["args"].to_string()).unwrap_or_default();
    d.ok(
        "the tutor's standing instructions are Learn's (links open in Learn), not the chat assistant's",
        tutor_launch.contains("You work inside Notolibra's Learn applet")
            && tutor_launch.contains("Links in Learn.")
            && !tutor_launch.contains("desktop Markdown knowledge workspace"),
        tutor_launch.chars().take(200).collect::<String>(),
    );

    // A link to an atom in the tutor's chat opens the atom in Learn, not its Markdown.
    let atom = format!("Learning/{title}/Atoms/Skills/Check skill.md");
    with(d, view, cx, |_, _, cx| {
        cx.emit(crate::learn::LearnEvent::Chat(crate::chat::ChatEvent::OpenLink {
            target: format!("Learning/{title}/Atoms/Skills/Check skill"),
            options: crate::host::LinkOptions::default(),
        }))
    });
    let opened = d
        .until(5000, cx, |cx| d.active(cx).1 == "learn" && look(view, cx, |p, _| p.selected.clone()).as_deref() == Some(atom.as_str()))
        .await
        .is_some();
    d.ok(
        "a link to an atom in the tutor's chat selects the atom on its lesson's page in Learn",
        opened,
        format!("{:?} {:?}", d.active(cx), look(view, cx, |p, _| p.selected.clone())),
    );

    // The lesson's other chats: New chat in the popup, and a fork, each a tutor of the lesson.
    with(d, view, cx, |p, _, cx| {
        if !p.tutor_open {
            p.toggle_tutor(cx)
        }
    });
    d.frames(60, cx).await;
    // New chat is the Chat applet's own button in the popup's chat header.
    let pane = look(view, cx, |p, _| p.tutor_chat_for_test());
    if let Some(pane) = &pane {
        let pane = pane.clone();
        with(d, view, cx, move |_, window, cx| pane.update(cx, |pane, cx| pane.new_chat(window, cx)));
    }
    d.frames(30, cx).await;
    let (_, shown) = look(view, cx, |p, _| p.tutor_for_test());
    let chats = look(view, cx, |p, _| {
        p.library_for_test().lessons.iter().find(|l| l.lesson.path == lesson_path).map(|l| l.lesson.chats.clone()).unwrap_or_default()
    });
    let side = shown.clone().filter(|s| *s != tutor && chats.contains(s));
    let note = read(vault, &lesson_path);
    d.ok(
        "New chat in the tutor popup's chat header starts another chat on the lesson, records it in the lesson and shows it",
        pane.is_some() && side.is_some() && note.contains("chats"),
        format!("{shown:?} {chats:?}"),
    );
    if let Some(side) = side {
        let skip = logged(log, "tool-result").len();
        send(d, vault, &side, "TOOL lesson_status {}", cx).await;
        let r = tool_result(d, log, skip, "lesson_status", title, cx).await;
        d.ok(
            "a chat started beside the tutor works on the lesson with its tools",
            r.as_ref().is_some_and(|v| v["isError"] != true),
            format!("{r:?}"),
        );
    }
    // Listed once it has a message, as in the Chat applet.
    let listed = pane.as_ref().map(|pane| look(view, cx, |_, cx| pane.read(cx).listed_ids_for_test(cx)));
    let mut expected: Vec<String> = std::iter::once(tutor.clone()).chain(chats.iter().cloned()).collect();
    expected.sort();
    let mut got = listed.clone().unwrap_or_default();
    got.sort();
    d.ok("the popup's chat list (the Chat applet's) lists the lesson's chats only", got == expected, format!("{listed:?} vs {expected:?}"));
    // Holding the pane would keep the chat hub alive past the restart below.
    drop(pane);
    with(d, view, cx, |p, window, cx| p.show_popup_chat(&tutor, window, cx));
    d.frames(30, cx).await;
    let back = look(view, cx, |p, _| p.tutor_for_test()).1;
    d.ok("the popup's chat menu goes back to the tutor", back.as_deref() == Some(tutor.as_str()), format!("{back:?}"));
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &tutor, cx)) == Some(false)).await;
    let reply = cx.update(|cx| {
        let hub = crate::chat::hub_in(vault, crate::chat::Space::Learn, cx)?;
        let engine = hub.read(cx).service.engine();
        engine
            .thread(&tutor)?
            .record
            .messages
            .iter()
            .rev()
            .find(|m| m.role == chat_model::Role::Assistant && m.turn_id.is_some())
            .map(|m| m.id.clone())
    });
    if let Some(reply) = reply {
        with(d, view, cx, |p, window, cx| {
            if let Some((_, pane)) = p.tutor_view.clone() {
                pane.update(cx, |pane, cx| pane.fork_from(&reply, window, cx));
            }
        });
        d.frames(30, cx).await;
        let (_, shown) = look(view, cx, |p, _| p.tutor_for_test());
        let chats = look(view, cx, |p, _| {
            p.library_for_test().lessons.iter().find(|l| l.lesson.path == lesson_path).map(|l| l.lesson.chats.clone()).unwrap_or_default()
        });
        d.ok(
            "a fork made in the tutor popup joins the lesson's chats and shows",
            shown.as_ref().is_some_and(|s| *s != tutor && chats.contains(s)) && chats.len() == 2,
            format!("{shown:?} {chats:?}"),
        );
        with(d, view, cx, |p, window, cx| p.show_popup_chat(&tutor, window, cx));
        d.frames(20, cx).await;
    } else {
        d.ok("a fork made in the tutor popup joins the lesson's chats and shows", false, "the tutor has no reply to fork from");
    }

    // The spaces keep their tools apart.
    use crate::app_tools::Category;
    use crate::chat::Space;
    d.ok(
        "Learn's chats get the Learn tools and not the chat tools; the Chat applet's the reverse",
        Category::Learn.offered_in(true)
            && !Category::Chats.offered_in(true)
            && Category::Chats.offered_in(false)
            && !Category::Learn.offered_in(false),
        "",
    );
    // Tutor and Progress take turns above the bar.
    with(d, view, cx, |p, _, cx| p.toggle_progress(cx));
    let (open, _) = look(view, cx, |p, _| p.tutor_for_test());
    d.ok("opening Progress closes the tutor popup", !open, open);

    // The app closing mid-reply: at the next start the tutor carries on by itself, in the
    // same session. The popup's pane goes first, so the closed hub has nothing left.
    with(d, view, cx, |p, _, _| p.tutor_view = None);
    send(d, vault, &tutor, "SPEED=20 WORDS=400 a long reply the app closes on", cx).await;
    let busy = d.until(5000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &tutor, cx)) == Some(true)).await.is_some();
    d.frames(60, cx).await;
    let before = logged(log, "launch").len();
    cx.update(|cx| {
        if let Some(hub) = crate::chat::hub_in(vault, Space::Learn, cx) {
            hub.update(cx, |hub, _| hub.service.shutdown());
        }
        crate::chat::forget_hub_for_test(vault, cx);
        crate::learn::agents::wake_closed(vault, cx);
    });
    let resumed = d
        .until(15_000, cx, |cx| {
            cx.update(|cx| {
                // Only the hub `wake_closed` opened: asking `hub_in` would open (and resume) one itself.
                crate::chat::chat_busy(vault, &tutor, cx).is_some()
                    && crate::chat::hub_in(vault, Space::Learn, cx).is_some_and(|h| {
                        h.read(cx)
                            .service
                            .engine()
                            .thread(&tutor)
                            .is_some_and(|t| t.record.messages.iter().any(|m| m.text.contains("type=\"resumed\"")))
                    })
            })
        })
        .await
        .is_some();
    // Two chats may resume (an agent too), and titles launch too; one launch is the tutor's, resumed.
    let resumed_launch = |a: &String| a.contains("--resume") && a.contains("# Role: the tutor");
    let relaunched =
        d.until(15_000, cx, |_| logged(log, "launch").iter().skip(before).any(|l| resumed_launch(&l["args"].to_string()))).await.is_some();
    let after: Vec<String> = logged(log, "launch").iter().skip(before).map(|l| l["args"].to_string()).collect();
    let same_session = after.iter().any(resumed_launch);
    d.ok(
        "a tutor cut off by the app closing resumes by itself when the app starts, in its session",
        busy && resumed && relaunched && same_session,
        format!(
            "busy {busy}, resumed {resumed}, relaunched {relaunched}, same session {same_session}: {:?}",
            after.iter().map(|a| a.chars().take(200).collect::<String>()).collect::<Vec<_>>()
        ),
    );
    let settled = d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &tutor, cx)) == Some(false)).await.is_some();
    let closed = cx.update(|cx| {
        crate::chat::hub_in(vault, Space::Learn, cx)
            .and_then(|h| h.read(cx).service.engine().thread(&tutor).map(|t| t.record.closed_mid_reply()))
    });
    d.ok("once resumed it is no longer marked cut off", settled && closed == Some(false), format!("{closed:?}"));

    // A new lesson is named as a chat is: the model's title (the fake answers with the
    // goal's TITLE[…]) names its note and folder, not the goal's first words.
    with(d, view, cx, |p, window, cx| p.start_new_lesson(window, cx));
    d.frames(200, cx).await;
    d.type_text("I want to learn how sorting works TITLE[Sorting algorithms]");
    d.frames(150, cx).await;
    with(d, view, cx, |p, _, cx| p.create_lesson(cx));
    let naming = look(view, cx, |p, _| p.draft.as_ref().is_some_and(|d| d.naming));
    let named = d.until(20_000, cx, |_| vault.join("Learning/Sorting algorithms/Sorting algorithms.md").exists()).await.is_some();
    let titled = logged(log, "title").iter().any(|t| {
        t["prompt"].as_str().is_some_and(|p| p.contains("a lesson in Notolibra's Learn applet") && p.contains("how sorting works"))
    });
    d.ok(
        "a new lesson gets a generated title, like a chat, before it is made",
        naming && named && titled,
        format!("naming {naming}, named {named}, title run {titled}"),
    );
    // After the restart check: a Tutor pane holding a chat pane would keep the old hub alive.
    tutor_places(d, view, vault, log, &lesson_path, title, &tutor, cx).await;
}

/// The composer's text of a Tutor pane's chat.
fn composer_text(tutor: &Entity<crate::learn::TutorPane>, cx: &mut AsyncApp) -> String {
    cx.update(|cx| tutor.read(cx).chat_for_test().map(|c| c.read(cx).composer.read(cx).text().to_owned()).unwrap_or_default())
}

/// Sends what a Tutor pane's (or the popup's) composer holds, with `text` added after its chips.
fn send_from(d: &Driver, chat: &Entity<crate::chat::ChatPane>, text: &str, cx: &mut AsyncApp) {
    let chat = chat.clone();
    let text = text.to_owned();
    d.with_window(cx, move |window, cx| {
        chat.update(cx, |chat, cx| {
            let held = chat.composer.read(cx).text().to_owned();
            chat.composer.update(cx, |editor, cx| editor.set_text(format!("{held}{text}"), cx));
            chat.send(window, cx);
        })
    });
}

/// The full text of the first message the fake Claude got after `skip` that holds `marker`.
async fn message_with(d: &Driver, log: &Path, skip: usize, marker: &str, cx: &mut AsyncApp) -> Option<String> {
    // A turn (it ends with the app's reply reminder), not a title run on the same words.
    let find = || {
        logged(log, "message")
            .into_iter()
            .skip(skip)
            .find_map(|m| m["full"].as_str().filter(|t| t.contains(marker) && t.contains("<reply_format>")).map(str::to_owned))
    };
    d.until(20_000, cx, |_| find().is_some()).await;
    find()
}

/// The tutor beyond the popup (docs/learn.md → The tutor's places): the
/// popup enlarged and shrunk, Open as a pane, the Tutor applet's lesson
/// picker and New chat, Add to Tutor from a native explainer, from the app's
/// browser and from a memory atom (each a chip naming where it came from,
/// the composer focused), the lesson context each message carries, and a
/// tutor's edits showing live.
#[allow(clippy::too_many_arguments)]
async fn tutor_places(
    d: &mut Driver,
    view: &Entity<LearnPane>,
    vault: &Path,
    log: &Path,
    lesson_path: &str,
    title: &str,
    tutor: &str,
    cx: &mut AsyncApp,
) {
    let learn_id = d.read(cx, |ws, _| ws.first_of_kind("learn")).unwrap_or_default();
    d.act(cx, |ws, window, cx| ws.activate(&learn_id, true, window, cx));
    with(d, view, cx, |p, _, cx| {
        p.show_lesson(lesson_path, cx);
        p.progress_open = false;
        p.selected = None;
        if !p.tutor_open {
            p.toggle_tutor(cx);
        }
    });
    d.frames(250, cx).await;
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, tutor, cx)) == Some(false)).await;
    let bounds = |cx: &mut AsyncApp| look(view, cx, |p, cx| p.tutor_chat_for_test().map(|c| c.read(cx).bounds.get()));
    let small = bounds(cx);
    with(d, view, cx, |p, _, cx| p.toggle_tutor_size(cx));
    d.frames(200, cx).await;
    let width = look(view, cx, |p, _| p.width.get());
    let large = bounds(cx);
    let grew = matches!((small, large), (Some(s), Some(l)) if f32::from(s.size.width) <= 561. && f32::from(l.size.width) > width - 48. && l.size.height > s.size.height);
    d.ok(
        "the tutor popup's enlarge button grows it to fill the Learn pane",
        grew && look(view, cx, |p, _| p.tutor_large),
        format!("{small:?} → {large:?} in a pane {width} wide"),
    );
    d.shot("tutor-enlarged", None, cx).await;
    with(d, view, cx, |p, _, cx| p.toggle_tutor_size(cx));
    d.frames(200, cx).await;
    let back = bounds(cx);
    d.ok("the same button shrinks it back", matches!((small, back), (Some(s), Some(b)) if (s.size.width - b.size.width).abs() < px(1.) && (s.size.height - b.size.height).abs() < px(1.)), format!("{small:?} → {back:?}"));

    // A message from the popup carries where the learner is.
    let skip = logged(log, "message").len();
    if let Some(chat) = look(view, cx, |p, _| p.tutor_chat_for_test()) {
        send_from(d, &chat, "Where am I?", cx);
    }
    let sent = message_with(d, log, skip, "Where am I?", cx).await.unwrap_or_default();
    let context = format!("learn lesson: [[{}|{title}]]", lesson_path.trim_end_matches(".md"));
    d.ok(
        "a message from the popup carries the lesson context: the lesson, its stage, what the learner is looking at and what's next",
        sent.contains(&context)
            && sent.contains("lesson stage: ")
            && sent.contains("the learner is looking at: the lesson's graph")
            && sent.contains("next for the learner: "),
        sent.chars().take(600).collect::<String>(),
    );
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, tutor, cx)) == Some(false)).await;

    // Open as a pane: the same chat in a Tutor pane beside Learn; the popup closes.
    let shown = look(view, cx, |p, _| p.tutor_for_test().1);
    with(d, view, cx, |p, _, cx| p.open_tutor_pane(cx));
    d.frames(300, cx).await;
    let tutor_id = d.read(cx, |ws, _| ws.first_of_kind("tutor")).unwrap_or_default();
    let Some(tutor_view) = d.read(cx, |ws, _| ws.tutor_view(&tutor_id)) else {
        d.ok("Open as a pane opens a Tutor pane", false, "no tutor pane");
        return;
    };
    let on = |cx: &mut AsyncApp| cx.update(|cx| tutor_view.read(cx).chat_id(cx));
    d.until(5000, cx, |cx| on(cx) == shown).await;
    let popup = look(view, cx, |p, _| p.tutor_for_test().0);
    let beside = d.read(cx, |ws, _| ws.visible_for_test(&learn_id) && ws.visible_for_test(&tutor_id));
    d.ok(
        "Open as a pane shows the popup's chat in a Tutor pane beside Learn, and closes the popup",
        on(cx) == shown && shown.is_some() && !popup && d.active(cx).1 == "tutor" && beside,
        format!("{:?} vs {shown:?}, popup {popup}, beside {beside}", on(cx)),
    );
    d.shot("tutor-pane", None, cx).await;

    // The lesson picker: another lesson's chats, then this one's again.
    let lesson_chats = |_: &mut AsyncApp, path: &str| {
        let note = read(vault, path);
        learn::lesson::Lesson::parse(path, &note).map(|l| l.tutor.into_iter().chain(l.chats).collect::<Vec<_>>()).unwrap_or_default()
    };
    let listed = |cx: &mut AsyncApp| {
        let mut ids = cx.update(|cx| tutor_view.read(cx).chat_for_test().map(|c| c.read(cx).listed_ids_for_test(cx)).unwrap_or_default());
        ids.sort();
        ids
    };
    let other = look(view, cx, |p, _| {
        p.library_for_test()
            .lessons
            .iter()
            .find(|l| l.lesson.path != lesson_path && l.lesson.tutor.is_some())
            .map(|l| l.lesson.path.clone())
    });
    let picker = cx.update(|cx| tutor_view.read(cx).lessons_for_test().len());
    if let Some(other) = &other {
        let (tv, path) = (tutor_view.clone(), other.clone());
        d.with_window(cx, move |window, cx| tv.update(cx, |t, cx| t.set_lesson(&path, None, window, cx)));
        d.frames(200, cx).await;
        let mut expected = lesson_chats(cx, other);
        expected.sort();
        let got = listed(cx);
        let showing = on(cx);
        d.ok(
            "the Tutor pane's lesson picker switches its chat list to the lesson's chats",
            picker >= 2 && got == expected && showing.as_ref().is_some_and(|s| expected.contains(s)),
            format!("{picker} lessons; {got:?} vs {expected:?}, showing {showing:?}"),
        );
        let (tv, path) = (tutor_view.clone(), lesson_path.to_owned());
        d.with_window(cx, move |window, cx| tv.update(cx, |t, cx| t.set_lesson(&path, None, window, cx)));
        d.frames(200, cx).await;
        let mut expected = lesson_chats(cx, lesson_path);
        expected.sort();
        let got = listed(cx);
        d.ok(
            "switching back lists this lesson's chats and goes back to the chat used last",
            got == expected && on(cx) == shown,
            format!("{got:?} vs {expected:?}, showing {:?}", on(cx)),
        );
    } else {
        d.ok("the Tutor pane's lesson picker switches its chat list to the lesson's chats", false, "no second lesson with a tutor");
    }
    let saved = d.read(cx, |ws, _| ws.pane(&tutor_id).map(|p| p.state.clone()));
    d.ok(
        "the Tutor pane keeps its lesson and chat in its saved state",
        saved.as_ref().is_some_and(|s| {
            s.get("lesson").and_then(|v| v.as_str()) == Some(lesson_path) && s.get("threadId").and_then(|v| v.as_str()) == shown.as_deref()
        }),
        format!("{saved:?}"),
    );

    // New chat: another chat with the lesson's tutor, recorded in the lesson.
    let before = lesson_chats(cx, lesson_path);
    let tv = tutor_view.clone();
    d.with_window(cx, move |window, cx| {
        if let Some(chat) = tv.read(cx).chat_for_test() {
            chat.update(cx, |chat, cx| chat.new_chat(window, cx));
        }
    });
    d.frames(150, cx).await;
    let after = lesson_chats(cx, lesson_path);
    let added: Vec<String> = after.iter().filter(|c| !before.contains(c)).cloned().collect();
    let role = added.first().and_then(|id| {
        cx.update(|cx| {
            crate::chat::hub_in(vault, crate::chat::Space::Learn, cx)
                .and_then(|h| h.read(cx).service.engine().thread(id).and_then(|t| t.record.meta.role()))
        })
    });
    d.ok(
        "New chat in the Tutor pane starts a chat with the lesson's tutor, records it in the lesson and shows it",
        added.len() == 1 && on(cx).as_ref() == added.first() && role.as_deref() == Some("tutor"),
        format!("{added:?}, showing {:?}, role {role:?}", on(cx)),
    );
    // Its messages carry the lesson context too.
    let skip = logged(log, "message").len();
    if let Some(chat) = cx.update(|cx| tutor_view.read(cx).chat_for_test()) {
        send_from(d, &chat, "Which lesson is this?", cx);
    }
    let sent = message_with(d, log, skip, "Which lesson is this?", cx).await.unwrap_or_default();
    d.ok(
        "a message from the Tutor pane carries the lesson context",
        sent.contains(&context) && sent.contains("lesson stage: ") && sent.contains("next for the learner: "),
        sent.chars().take(600).collect::<String>(),
    );
    let side = added.first().cloned().unwrap_or_default();
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &side, cx)) == Some(false)).await;

    // Add to Tutor from an explainer drawn in Learn: select, then the toolbar's button.
    let page = format!("Learning/{title}/Content/Check skill.html");
    let html = "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Check skill</title>\n<script src=\"explainer.js\"></script>\n<header><h1>Check skill</h1></header>\n<section id=\"rule\"><h2>The rule</h2><p>Multiply the local derivative by the upstream gradient.</p></section>\n";
    let _ = std::fs::write(vault.join(&page), html);
    let scans = look(view, cx, |p, _| p.scans);
    crate::index::of(vault).touched([page.clone()]);
    scanned(d, view, scans, cx).await;
    d.act(cx, |ws, window, cx| ws.activate(&learn_id, true, window, cx));
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&page, cx));
    d.until(5000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.drawn.0 > 0))).await;
    d.frames(150, cx).await;
    let units = look(view, cx, |p, _| p.explainer_units_for_test());
    let unit = units.iter().find(|u| u.1.contains("upstream gradient")).cloned();
    let mut points = None;
    if let Some((index, text, _, _)) = &unit {
        let from = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find("local").unwrap_or(0)));
        let to = look(view, cx, |p, _| p.explainer_point_for_test(*index, text.find("gradient").map_or(0, |i| i + "gradient".len())));
        points = Some((from, to));
        if let (Some(from), Some(to)) = (from, to) {
            crate::checks::learn::explainer::checks::drag(d, from, to, 6, cx).await;
        }
    }
    let selected = look(view, cx, |p, _| p.explainer_selection());
    let toolbar = look(view, cx, |p, _| p.tutor_toolbar_for_test());
    let shown = look(view, cx, |p, _| (p.page.clone(), p.explainer_scroll_for_test(), p.reading_chrome_for_test(), p.width.get()));
    d.ok(
        "selecting text in an explainer drawn in Learn shows the Add to Tutor toolbar by it",
        selected.as_ref().is_some_and(|s| s.text == "local derivative by the upstream gradient") && toolbar.is_some(),
        format!("{selected:?} {toolbar:?}; {} units, drag {points:?}, {shown:?}", units.len()),
    );
    d.shot("tutor-toolbar", None, cx).await;
    let quoted = |cx: &mut AsyncApp| composer_text(&tutor_view, cx);
    if let Some(end) = toolbar {
        // The toolbar's button, centred on the selection's end, just below it.
        crate::checks::learn::explainer::checks::click_at(d, point(end.right(), end.bottom() + px(19.)), 1, false, cx).await;
    }
    let chip = d.until(3000, cx, |cx| quoted(cx).contains("brain-context://v1/explainer-selection/")).await.is_some();
    let focused = d
        .with_window(cx, |window, cx| {
            tutor_view.read(cx).chat_for_test().is_some_and(|c| c.read(cx).composer.focus_handle(cx).is_focused(window))
        })
        .unwrap_or(false);
    let text = quoted(cx);
    let tutor_count = d.read(cx, |ws, _| ws.ordered_panes().iter().filter(|id| ws.pane(id).is_some_and(|p| p.kind == "tutor")).count());
    // The Tutor pane is on screen beside Learn: the chip goes to the chat it shows (`side`).
    let fresh = |cx: &mut AsyncApp, not: &[String]| on(cx).filter(|c| !not.contains(c) && lesson_chats(cx, lesson_path).contains(c));
    let visible = d.read(cx, |ws, _| ws.visible_for_test(&tutor_id));
    d.ok(
        "the toolbar's Add to Tutor puts the selection in the Tutor pane on screen, in the chat it shows, as a quote chip naming the explainer and its section, the composer focused",
        chip && text.contains("[Check skill · §1 The rule]") && focused && tutor_count == 1 && visible && on(cx).as_deref() == Some(side.as_str()),
        format!("{text:?}, focused {focused}, {tutor_count} tutor panes, visible {visible}, showing {:?} (was {side})", on(cx)),
    );
    d.shot("tutor-quote", None, cx).await;
    let skip = logged(log, "message").len();
    if let Some(chat) = cx.update(|cx| tutor_view.read(cx).chat_for_test()) {
        send_from(d, &chat, "What does upstream mean here?", cx);
    }
    let sent = message_with(d, log, skip, "What does upstream mean here?", cx).await.unwrap_or_default();
    d.ok(
        "the quote reaches the tutor with the explainer, its section and the passage",
        sent.contains("kind=\"explainer-selection\"")
            && sent.contains(&format!("explainer: [[{page}|Check skill]]"))
            && sent.contains("where: section 1 “The rule” (paragraph)")
            && sent.contains("local derivative by the upstream gradient")
            && sent.contains("the learner is looking at: the explainer"),
        sent.chars().take(900).collect::<String>(),
    );
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &side, cx)) == Some(false)).await;

    // The same page in the app's browser: its own toolbar, through the page-to-app bridge.
    with(d, view, cx, |p, _, cx| p.open_explainer_in_browser(cx));
    let browsed = d.until(5000, cx, |cx| d.active(cx).1 == "browser").await.is_some();
    let browser_tab = d.active(cx).0;
    // Selects the paragraph as a person would (a range, then the mouse coming up), and says whether the toolbar showed.
    let select = "(function go(n) { const p = document.documentElement.dataset.explainer && document.querySelector('main section p'); if (!p) { if (n < 80) setTimeout(() => go(n + 1), 25); return; } const r = document.createRange(); r.selectNodeContents(p); const s = getSelection(); s.removeAllRanges(); s.addRange(r); document.dispatchEvent(new MouseEvent('mouseup', { bubbles: true })); setTimeout(() => { if (document.querySelector('.tutor-bar button')) console.log('\\u0001notolibra-test tutor-bar shown'); }, 60); })(0)";
    let click = "(function go(n) { const b = document.querySelector('.tutor-bar button'); if (b) { b.click(); console.log('\\u0001notolibra-test tutor-bar clicked'); } else if (n < 40) setTimeout(() => go(n + 1), 25); })(0)";
    async fn script(d: &Driver, tab: &str, script: &str, report: &str, cx: &mut AsyncApp) -> bool {
        for _ in 0..20 {
            let state = d.act(cx, |ws, _, cx| {
                let browser = ws.browser_for_test(tab)?;
                browser.read(cx).run_script(script);
                Some(browser.read(cx).page_state())
            });
            let Some(Some(state)) = state else { return false };
            for _ in 0..12 {
                d.frames(2, cx).await;
                if state.lock().unwrap().test_reports.iter().any(|r| r.contains(report)) {
                    return true;
                }
            }
        }
        false
    }
    let shown_bar = browsed && script(d, &browser_tab, select, "tutor-bar shown", cx).await;
    let tutor_visible = d.read(cx, |ws, _| ws.visible_for_test(&tutor_id));
    d.frames(60, cx).await;
    d.shot("tutor-browser-toolbar", None, cx).await;
    let clicked = shown_bar && script(d, &browser_tab, click, "tutor-bar clicked", cx).await;
    let chip = d.until(5000, cx, |cx| quoted(cx).contains("brain-context://v1/explainer-selection/")).await.is_some();
    let text = quoted(cx);
    d.ok(
        "Add to Tutor in the app's browser (the page's toolbar, through the explainer bridge) reaches the Tutor pane as a quote chip with its section: the chat shown if the pane was on screen, else a new one",
        shown_bar && clicked && chip && text.contains("[Check skill · §1 The rule]") && d.active(cx).1 == "tutor" && if tutor_visible { on(cx).as_deref() == Some(side.as_str()) } else { fresh(cx, std::slice::from_ref(&side)).is_some() },
        format!("browsed {browsed}, toolbar {shown_bar}, clicked {clicked}, tutor visible {tutor_visible}: {text:?} ({:?}, showing {:?})", d.active(cx), on(cx)),
    );
    let side = on(cx).unwrap_or_default();
    // Cleared for the next chip.
    let tv = tutor_view.clone();
    d.with_window(cx, move |_, cx| {
        if let Some(chat) = tv.read(cx).chat_for_test() {
            chat.update(cx, |chat, cx| chat.composer.update(cx, |e, cx| e.set_text(String::new(), cx)));
        }
    });

    // A memory atom: Ask the tutor on its card.
    let memory = format!("Learning/{title}/Atoms/Decks/Check memories.md#Check fact");
    d.act(cx, |ws, window, cx| ws.activate(&learn_id, true, window, cx));
    with(d, view, cx, |p, _, cx| {
        p.close_explainer(cx);
        p.show_lesson(lesson_path, cx);
        p.select_atom(Some(memory.clone()), cx);
    });
    // The Tutor pane hidden (its group toggled off): the next one starts a new chat.
    let hidden = d.act(cx, |ws, window, cx| {
        let group = ws.group_of_pane(&tutor_id)?;
        ws.set_panes_visible(&[group], false, window, cx);
        Some(!ws.visible_for_test(&tutor_id))
    });
    d.frames(200, cx).await;
    d.shot("tutor-atom-card", None, cx).await;
    with(d, view, cx, |p, _, cx| p.ask_tutor_about(&memory, "its card in the lesson's graph", false, cx));
    let chip = d.until(3000, cx, |cx| quoted(cx).contains("brain-context://v1/learn-atom/")).await.is_some();
    let text = quoted(cx);
    let added = fresh(cx, std::slice::from_ref(&side));
    d.ok(
        "Ask the tutor on a memory's card, the Tutor pane hidden, shows it again with the atom in a new chat's composer",
        hidden == Some(Some(true)) && chip && text.contains("[Check fact]") && d.active(cx).1 == "tutor" && added.is_some(),
        format!("hidden {hidden:?}: {text:?}, showing {:?} (was {side})", on(cx)),
    );
    let _side = added.unwrap_or_default();
    let side = on(cx).unwrap_or_default();
    let skip = logged(log, "message").len();
    if let Some(chat) = cx.update(|cx| tutor_view.read(cx).chat_for_test()) {
        send_from(d, &chat, "Help me remember this.", cx);
    }
    let sent = message_with(d, log, skip, "Help me remember this.", cx).await.unwrap_or_default();
    d.ok(
        "the atom reaches the tutor with its question, its answer held back, and where it came from",
        sent.contains("kind=\"learn-atom\"")
            && sent.contains("memory atom: [[")
            && sent.contains("hasn't seen it yet")
            && sent.contains("attached from: its card"),
        sent.chars().take(900).collect::<String>(),
    );
    d.until(20_000, cx, |cx| cx.update(|cx| crate::chat::chat_busy(vault, &side, cx)) == Some(false)).await;
    // From its review screen too.
    d.act(cx, |ws, window, cx| ws.activate(&learn_id, true, window, cx));
    with(d, view, cx, |p, window, cx| p.practise(&memory, window, cx));
    d.frames(150, cx).await;
    let reviewing = look(view, cx, |p, _| p.session.is_some());
    with(d, view, cx, |p, _, cx| p.ask_tutor_about(&memory, "the review screen, while recalling it", false, cx));
    let chip = d.until(3000, cx, |cx| quoted(cx).contains("brain-context://v1/learn-atom/")).await.is_some();
    d.ok(
        "Ask the tutor on a memory's review screen attaches it too",
        reviewing && chip,
        format!("reviewing {reviewing}: {:?}", quoted(cx)),
    );
    let tv = tutor_view.clone();
    d.with_window(cx, move |_, cx| {
        if let Some(chat) = tv.read(cx).chat_for_test() {
            chat.update(cx, |chat, cx| chat.composer.update(cx, |e, cx| e.set_text(String::new(), cx)));
        }
    });
    with(d, view, cx, |p, _, cx| p.end_session(cx));

    // Live: the tutor rewords the memory; its open card shows it without reopening.
    with(d, view, cx, |p, _, cx| {
        p.show_lesson(lesson_path, cx);
        p.select_atom(Some(memory.clone()), cx);
    });
    d.act(cx, |ws, window, cx| ws.activate(&learn_id, true, window, cx));
    d.frames(100, cx).await;
    let skip = logged(log, "tool-result").len();
    send(d, vault, tutor, &format!("TOOL write_deck {}", serde_json::json!({ "deck": "Check memories", "cards": [{ "heading": "Check fact", "fields": { "question": "What does the check check, live?" } }] })), cx).await;
    let r = tool_result(d, log, skip, "write_deck", "Check memories", cx).await;
    let live = d
        .until(8000, cx, |cx| {
            look(view, cx, |p, _| {
                p.selected.as_deref() == Some(memory.as_str())
                    && p.docs
                        .borrow()
                        .keys()
                        .any(|k| k.starts_with(&format!("{memory}#card")) && k.contains("What does the check check, live?"))
            })
        })
        .await
        .is_some();
    d.ok(
        "a tutor's edit to a card (write_deck) shows on its open card without reopening it",
        r.as_ref().is_some_and(|v| v["isError"] != true) && live,
        format!("{r:?}"),
    );
    d.shot("tutor-live-atom", None, cx).await;
    // An explainer rewritten on disk (as the explainer agent would) is drawn again in place.
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&page, cx));
    d.until(5000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.drawn.0 > 0))).await;
    d.frames(100, cx).await;
    let _ = std::fs::write(
        vault.join(&page),
        html.replace("</p></section>", "</p><p>A second paragraph, from the explainer agent.</p></section>"),
    );
    crate::index::of(vault).touched([page.clone()]);
    let redrawn = d
        .until(8000, cx, |cx| look(view, cx, |p, _| p.explainer_units_for_test().iter().any(|u| u.1.contains("from the explainer agent"))))
        .await
        .is_some();
    d.ok(
        "an explainer rewritten on disk is drawn again in Learn without reopening it",
        redrawn && look(view, cx, |p, _| p.page == Page::Explainer(page.clone())),
        "",
    );
    with(d, view, cx, |p, _, cx| p.close_explainer(cx));
    drop(tutor_view);
}
