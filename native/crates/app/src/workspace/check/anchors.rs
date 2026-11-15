//! `NOTOLIBRA_PANES_TEST=anchors`: links to headings and blocks open their
//! note there, as `NoteDocument` shows a `location` (native/README.md,
//! Pane workspace → Links to headings and blocks). Each link is clicked in
//! a note through the window's event path, then frames are drawn one at a
//! time and every frame that shows the destination is read: the caret must
//! be at the target, the target's line centred in the view, and that true
//! from the first frame that draws it (no frame of the note's top).
//!
//! Cases: a heading (in a note with frontmatter, so positions are the
//! body's), a nested heading path, a duplicate heading, a `^id` block, a
//! Markdown link's encoded fragment into a folded section (which opens),
//! a missing heading in an open note (it stays where it was) and in a new
//! one (the start), the same note's `[[#Heading]]` (in place), an open
//! note reused without a reload, back and forward (the viewport each entry
//! was left at, and the fragment in the entry), and a 290 KB note opened in
//! a new tab (built a frame after the swap).

use super::*;
use crate::editor::NoteEditor;

const SOURCE: &str = "Anchors/Source.md";
const TARGET: &str = "Anchors/Target.md";
const LONG: &str = "Anchors/Long.md";
const PRACTICE: &str = "Practice.md";

fn filler(count: usize, tag: &str) -> String {
    (0..count)
        .map(|i| {
            format!("Filler {tag} {i}: a paragraph long enough to wrap across a line or two of the note's column, so the note scrolls.\n\n")
        })
        .collect()
}

fn target_note() -> String {
    format!(
        "---\ntags: [anchors]\n---\n# Target\n\n{}## Notes\n\nThe first notes.\n\n{}## Second heading\n\nUnder the second heading.\n\n{}# Part one\n\n## Details\n\nPart one's details.\n\n{}# Part two\n\n## Notes\n\nPart two's notes.\n\n## Details\n\nPart two's details.\n\n{}A quoted thought, with an id. ^quote-id\n\n{}## Folded parent\n\n{}### Folded child\n\nInside the folded section.\n\n{}",
        filler(12, "a"),
        filler(12, "b"),
        filler(12, "c"),
        filler(12, "d"),
        filler(12, "e"),
        filler(12, "f"),
        filler(6, "g"),
        filler(12, "h"),
    )
}

const LINKS: &[&str] = &[
    "[[Target#Second heading]]",
    "[[Target#Part two#Details]]",
    "[[Target#Notes]]",
    "[[Target#^quote-id]]",
    "[child](Target.md#Folded%20child)",
    "[[Target#Nowhere]]",
    "[[Practice#Nowhere]]",
    "[[#Later section]]",
    "[[Long#Section 780]]",
];

fn source_note() -> String {
    let links: String = LINKS.iter().map(|link| format!("- {link}\n")).collect();
    format!("# Source\n\n{links}\n{}## Later section\n\nThe end of the source.\n\n{}", filler(30, "s"), filler(12, "t"))
}

fn long_note() -> String {
    (0..800).map(|i| format!("## Section {i}\n\n{}", filler(3, &format!("section {i}")))).collect()
}

/// What a frame showed of a note pane.
#[derive(Clone, Debug, Default)]
struct Shown {
    pane: String,
    resource: String,
    caret: u32,
    scroll: f32,
    /// The caret line's centre less the view's, in points.
    off_centre: f32,
    /// Whether the caret's line is inside the view.
    visible: bool,
    laid_out: bool,
    status: String,
}

fn editor(ws: &PaneWorkspace, pane: &str, cx: &App) -> Option<Entity<NoteEditor>> {
    ws.note_view(pane).map(|note| note.read(cx).editor())
}

fn shown(run: &Run, cx: &mut AsyncApp) -> Shown {
    run.read(cx, |ws, cx| {
        let Some(pane) = ws.active_pane() else { return Shown::default() };
        let resource = ws.pane(&pane).and_then(|p| p.resource.clone()).unwrap_or_default();
        let status = ws.note_view(&pane).map(|n| n.read(cx).status_for_test().to_string()).unwrap_or_default();
        let Some(editor) = editor(ws, &pane, cx) else { return Shown { pane, resource, ..Default::default() } };
        let editor = editor.read(cx);
        let caret = editor.selection().head;
        let (bounds, height) = editor.viewport_for_test(caret);
        let (point, height) = (editor.point_for_test(caret).unwrap_or_default(), height.unwrap_or_default());
        let middle = f32::from(point.y + height / 2.);
        let centre = f32::from(bounds.top() + bounds.size.height / 2.);
        Shown {
            pane,
            resource,
            caret,
            scroll: f32::from(editor.scroll_y()),
            off_centre: middle - centre,
            visible: point.y >= bounds.top() && point.y + height <= bounds.bottom(),
            laid_out: f32::from(editor.typography_for_test().4) > 0.,
            status,
        }
    })
}

/// Where `needle` starts in a pane's editor text.
fn find(run: &Run, cx: &mut AsyncApp, pane: &str, needle: &str, last: bool) -> Option<u32> {
    run.read(cx, |ws, cx| {
        let editor = editor(ws, pane, cx)?;
        let text = editor.read(cx).text();
        let at = if last { text.rfind(needle) } else { text.find(needle) };
        at.map(|at| at as u32)
    })
}

/// Shows the source note (scrolled to `scroll`) and clicks `link` in it.
async fn click(run: &Run, cx: &mut AsyncApp, source: &str, link: &str, scroll: f32) -> bool {
    run.act(cx, |ws, window, cx| ws.activate(source, true, window, cx));
    run.settle(10, cx).await;
    let editor = run.read(cx, |ws, cx| editor(ws, source, cx));
    let Some(editor) = editor else { return false };
    let _ = cx.update(|cx| editor.update(cx, |editor, cx| editor.scroll_to_for_test(px(scroll), cx)));
    run.settle(4, cx).await;
    let Some(at) = find(run, cx, source, link, false) else { return false };
    // The middle of the link's text, a little below the caret's top.
    let point = cx.update(|cx| editor.read(cx).point_for_test(at + link.len() as u32 / 2));
    let Some(point) = point else { return false };
    let (x, y) = (f32::from(point.x), f32::from(point.y) + 8.);
    run.mouse(mac::MouseKind::Down, x, y);
    run.mouse(mac::MouseKind::Up, x, y);
    true
}

/// Draws frames one at a time until the active pane shows `resource` with
/// its caret at `caret` (3 s at most). Returns every frame showing it
/// with the caret there, and the time from the click to the first.
async fn frames(run: &Run, cx: &mut AsyncApp, resource: &str, caret: Option<u32>) -> (Vec<Shown>, Option<f64>) {
    let start = Instant::now();
    let mut seen: Vec<Shown> = Vec::new();
    let mut first = None;
    let mut settled = 0;
    while start.elapsed() < Duration::from_secs(3) && settled < 12 {
        run.draw();
        let now = shown(run, cx);
        if now.resource == resource && now.laid_out && caret.is_none_or(|c| now.caret == c) {
            first.get_or_insert(start.elapsed().as_secs_f64() * 1000.);
            seen.push(now);
            settled += 1;
        } else if now.resource == resource && now.laid_out && !seen.is_empty() {
            seen.push(now);
            settled += 1;
        }
        run.wait(4, cx).await;
    }
    (seen, first)
}

/// Every frame drawn showing the target had it centred and on screen.
fn steady(frames: &[Shown]) -> bool {
    !frames.is_empty() && frames.iter().all(|f| f.visible && f.off_centre.abs() <= 2. && (f.scroll - frames[0].scroll).abs() < 0.5)
}

fn describe(frames: &[Shown]) -> String {
    let first = frames.first().cloned().unwrap_or_default();
    let last = frames.last().cloned().unwrap_or_default();
    format!("{} frames; first {first:?}; last {last:?}", frames.len())
}

pub(super) async fn anchors(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    let _ = std::fs::create_dir_all(vault.join("Anchors"));
    let _ = std::fs::write(vault.join(SOURCE), source_note());
    let _ = std::fs::write(vault.join(TARGET), target_note());
    let _ = std::fs::write(vault.join(LONG), long_note());
    // The index sees the new notes before links resolve to them.
    let index = crate::index::of(&vault);
    for _ in 0..300 {
        if index.catalog_now().is_some_and(|c| c.is_note(LONG) && c.is_note(SOURCE) && c.is_note(TARGET)) {
            break;
        }
        run.draw();
        run.wait(10, cx).await;
    }
    let welcome = run.read(cx, |ws, _| ws.pane_titled("Welcome")[0].clone());
    let mut source = String::new();
    let path = vault.join(SOURCE);
    run.act(cx, |ws, window, cx| {
        source = ws
            .open_note(&path, Some(&welcome), super::super::LinkOptions { keep: true, ..Default::default() }, None, false, window, cx)
            .unwrap_or_default()
    });
    run.settle(20, cx).await;
    let group = run.read(cx, |ws, _| ws.layout.group_of(&source).map(|g| g.id.clone())).unwrap_or_default();

    // A heading, in a note with frontmatter: a new tab, centred from its first frame.
    click(run, cx, &source, LINKS[0], 0.).await;
    let (seen, at) = frames(run, cx, TARGET, None).await;
    let target = seen.first().map(|f| f.pane.clone()).unwrap_or_default();
    let expected = find(run, cx, &target, "## Second heading", false);
    let last = seen.last().cloned().unwrap_or_default();
    check.ok(
        "a heading link opens its note at the heading, centred, from the first frame",
        Some(last.caret) == expected && last.scroll > 0. && steady(&seen) && last.status.is_empty(),
        format!("expected {expected:?}; {}", describe(&seen)),
    );
    log::info!("panes: anchors: heading shown {:.1} ms after the click", at.unwrap_or(f64::NAN));
    run.shot("anchors-heading");
    let entities = run.read(cx, |ws, cx| (ws.note_entity(&target), editor(ws, &target, cx).map(|e| e.entity_id())));
    let tabs = run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.len()));

    // A nested path, into the note already open: reused in place, no reload.
    click(run, cx, &source, LINKS[1], 0.).await;
    let expected = find(run, cx, &target, "## Details", true);
    let (seen, _) = frames(run, cx, TARGET, expected).await;
    let last = seen.last().cloned().unwrap_or_default();
    check.ok(
        "a nested heading path finds the heading after its parent",
        Some(last.caret) == expected && steady(&seen),
        format!("expected {expected:?}; {}", describe(&seen)),
    );
    let reused = run.read(cx, |ws, cx| (ws.note_entity(&target), editor(ws, &target, cx).map(|e| e.entity_id())));
    let tabs_now = run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.len()));
    check.ok(
        "an open note scrolls in place (same view and editor, no new tab)",
        reused == entities && tabs_now == tabs && last.pane == target,
        format!("{entities:?} → {reused:?}, tabs {tabs:?} → {tabs_now:?}"),
    );

    // A duplicate heading: the first.
    click(run, cx, &source, LINKS[2], 0.).await;
    let expected = find(run, cx, &target, "## Notes", false);
    let (seen, _) = frames(run, cx, TARGET, expected).await;
    let last = seen.last().cloned().unwrap_or_default();
    check.ok(
        "a duplicate heading goes to the first",
        Some(last.caret) == expected && steady(&seen),
        format!("expected {expected:?}; {}", describe(&seen)),
    );

    // A block id.
    click(run, cx, &source, LINKS[3], 0.).await;
    let expected = find(run, cx, &target, "A quoted thought", false);
    let (seen, _) = frames(run, cx, TARGET, expected).await;
    let last = seen.last().cloned().unwrap_or_default();
    check.ok(
        "a block id goes to its block",
        Some(last.caret) == expected && steady(&seen),
        format!("expected {expected:?}; {}", describe(&seen)),
    );

    // A Markdown link's encoded fragment, inside a folded section.
    let folded = run.read(cx, |ws, cx| editor(ws, &target, cx));
    let collapsed = folded.as_ref().map(|e| cx.update(|cx| e.update(cx, |e, cx| e.fold_for_test("Folded parent", cx))));
    run.settle(4, cx).await;
    let before = folded.as_ref().and_then(|e| cx.update(|cx| e.read(cx).collapsed_for_test("Folded parent")));
    click(run, cx, &source, LINKS[4], 0.).await;
    let expected = find(run, cx, &target, "### Folded child", false);
    let (seen, _) = frames(run, cx, TARGET, expected).await;
    let last = seen.last().cloned().unwrap_or_default();
    let after = folded.as_ref().and_then(|e| cx.update(|cx| e.read(cx).collapsed_for_test("Folded parent")));
    check.ok(
        "a link into a folded section opens the fold",
        collapsed == Some(true) && before == Some(true) && after == Some(false) && Some(last.caret) == expected && steady(&seen),
        format!("folded {collapsed:?} {before:?} → {after:?}; expected {expected:?}; {}", describe(&seen)),
    );
    run.shot("anchors-folded");

    // A missing heading in the open note: an error; the view stays.
    let kept = shown(run, cx);
    click(run, cx, &source, LINKS[5], 0.).await;
    let mut now = Shown::default();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        run.draw();
        now = shown(run, cx);
        if now.resource == TARGET && !now.status.is_empty() {
            break;
        }
        run.wait(8, cx).await;
    }
    check.ok(
        "a missing heading says so and leaves an open note where it was",
        now.status == "Heading or block “Nowhere” was not found." && now.caret == kept.caret && (now.scroll - kept.scroll).abs() < 0.5,
        format!("{kept:?} → {now:?}"),
    );
    run.act(cx, |ws, _, cx| {
        if let Some(note) = ws.note_view(&target) {
            note.update(cx, |note, cx| note.go_to_fragment("", cx));
        }
    });

    // Back and forward: the viewport each entry was left at, over its fragment.
    click(run, cx, &source, LINKS[0], 30.).await;
    let expected = find(run, cx, &target, "## Second heading", false);
    let (seen, _) = frames(run, cx, TARGET, expected).await;
    let left = seen.last().cloned().unwrap_or_default();
    let entry = run.read(cx, |ws, _| ws.navigation.target(&group, 0).cloned());
    check.ok(
        "a visit records its fragment",
        entry.as_ref().is_some_and(|e| e.path == TARGET && e.fragment.as_deref() == Some("Second heading")),
        format!("{entry:?}"),
    );
    // The reader scrolls back to the top before going back.
    if let Some(e) = run.read(cx, |ws, cx| editor(ws, &target, cx)) {
        let _ = cx.update(|cx| e.update(cx, |e, cx| e.scroll_to_for_test(px(0.), cx)));
    }
    run.settle(4, cx).await;
    run.key(33, "[", mac::CMD);
    run.settle(20, cx).await;
    let back = shown(run, cx);
    run.key(30, "]", mac::CMD);
    run.settle(20, cx).await;
    let forward = shown(run, cx);
    check.ok("back shows the note left where it was left", back.resource == SOURCE && (back.scroll - 30.).abs() < 0.5, format!("{back:?}"));
    check.ok(
        "forward shows the linked note where it was left (its viewport, as Electron), not its fragment again",
        forward.resource == TARGET && forward.scroll.abs() < 0.5 && left.scroll > 0.,
        format!("left at {:.1}, {forward:?}", left.scroll),
    );

    // The same note's heading: in place.
    let entity = run.read(cx, |ws, _| ws.note_entity(&source));
    let tabs = run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.len()));
    click(run, cx, &source, LINKS[7], 0.).await;
    let expected = find(run, cx, &source, "## Later section", false);
    let (seen, _) = frames(run, cx, SOURCE, expected).await;
    let last = seen.last().cloned().unwrap_or_default();
    let after = (run.read(cx, |ws, _| ws.note_entity(&source)), run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.len())));
    check.ok(
        "a same-note heading link scrolls the note in place",
        Some(last.caret) == expected && last.pane == source && last.scroll > 0. && steady(&seen) && after == (entity, tabs),
        format!("expected {expected:?}; {}; {after:?}", describe(&seen)),
    );

    // A missing heading in a note opened now: its start, and the error.
    click(run, cx, &source, LINKS[6], 0.).await;
    let (seen, _) = frames(run, cx, PRACTICE, None).await;
    let last = seen.last().cloned().unwrap_or_default();
    check.ok(
        "a missing heading in a newly opened note opens it at the start, with the error",
        last.status == "Heading or block “Nowhere” was not found."
            && last.scroll == 0.
            && last.caret == 0
            && seen.iter().all(|f| f.scroll == 0.),
        describe(&seen),
    );

    // A 290 KB note in a new tab: built a frame after the swap, and on
    // the section from the first frame that draws it.
    let previews: Vec<String> = run.read(cx, |ws, _| {
        ws.layout
            .group(&group)
            .map(|g| g.views.iter().filter(|v| ws.pane(v).is_some_and(|p| p.is_preview())).cloned().collect())
            .unwrap_or_default()
    });
    for preview in previews {
        run.act(cx, |ws, window, cx| ws.close(&preview, window, cx));
    }
    run.settle(10, cx).await;
    click(run, cx, &source, LINKS[8], 0.).await;
    let (seen, at) = frames(run, cx, LONG, None).await;
    let long = seen.first().map(|f| f.pane.clone()).unwrap_or_default();
    let expected = find(run, cx, &long, "## Section 780", false);
    let last = seen.last().cloned().unwrap_or_default();
    check.ok(
        "a long note opens on the section from its first frame",
        Some(last.caret) == expected && last.scroll > 10_000. && steady(&seen),
        format!("expected {expected:?}; {}", describe(&seen)),
    );
    log::info!(
        "panes: anchors: a {} KB note shown at its section {:.1} ms after the click",
        long_note().len() / 1024,
        at.unwrap_or(f64::NAN)
    );
    run.shot("anchors-long");
}
