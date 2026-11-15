//! `NOTOLIBRA_PANES_TEST=tabswitch`: how quickly a tab switch shows the new
//! tab and then its contents (native/README.md, Pane workspace → Tab
//! switching). The note group gets a dozen tabs in the background: long
//! practice logs (tables, callouts, code and links), short notes, and, when
//! the vault has them, a PDF (`Reading.pdf`), an EPUB (`Book.epub`) and a
//! web page. `archive/electron/scripts/native-editor/tab-switch-vault.py` writes such a vault
//! (3,800 notes); otherwise the scratch vault gets two long logs.
//!
//! Each switch is a press on the tab (through AppKit, as a click arrives).
//! It measures the press's handling, the press to the end of the next frame
//! (the swap: the new tab active and its pane drawn), and the press to the
//! frame where the contents are complete, with the longest gap between
//! frames meanwhile. Cases: never shown (cold), shown a moment ago (warm),
//! shown once then hidden for a while, and ⌘-number and ⌃Tab.
//!
//! `NOTOLIBRA_TABS_LOOP=<seconds>` instead switches to freshly unmounted
//! tabs for that long, for `sample` to see what a cold switch does.

use super::*;
use pane_layout::layout::PaneDescriptor;

/// A frame at 60 Hz, the swap's budget, with the runner's allowance.
const SWAP_MS: f64 = 16.;
/// The longest a frame may wait while a cold tab loads: two 60 Hz frames.
const LOADING_GAP_MS: f64 = 34.;

#[derive(Clone)]
struct Tab {
    id: String,
    kind: String,
    name: String,
}

struct Switch {
    handled: f64,
    swap: f64,
    content: f64,
    longest: f64,
    active: bool,
    ready_at_swap: bool,
}

/// The longest gap between frames so far. A hidden window's Metal layer
/// sometimes waits a second for a drawable (README, "Background
/// verification"); such a wait is logged and not counted.
fn gap(longest: f64, interval: f64) -> f64 {
    if (990. ..1100.).contains(&interval) {
        log::info!("tabs: a {interval:.0} ms wait for a drawable (hidden window), not counted");
        return longest;
    }
    longest.max(interval)
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.
}

/// Whether a pane's view shows its complete contents.
pub(super) fn ready(ws: &PaneWorkspace, id: &str, cx: &App) -> bool {
    match ws.contents.get(id) {
        Some(PaneContent::Note(note)) => note.read(cx).is_loaded(),
        Some(PaneContent::Pdf(pdf)) => pdf.read(cx).is_ready(),
        Some(PaneContent::Epub(epub)) => epub.read(cx).is_ready(),
        Some(PaneContent::Browser(browser)) => browser.read(cx).has_loaded_page(),
        Some(_) => true,
        None => false,
    }
}

/// A long practice log, like the ones in Macklin's vault: daily sections
/// with a callout, a table, code and tasks.
pub(super) fn practice_log(title: &str) -> String {
    let mut out = format!("# {title}\n\nPractice sessions, problems and what I learned.\n\n");
    for day in 1..=25 {
        out += &format!(
            "## Day {day}\n\n> [!note] Session notes\n> Worked through two problems; see [[Welcome]] and [[Practice]].\n> - Two pointers\n> - Sliding window\n\n"
        );
        out += "| Problem | Difficulty | Time | Result | Notes |\n| --- | --- | --- | --- | --- |\n";
        for row in 0..8 {
            out += &format!(
                "| Problem {day}-{row} | Medium | {} min | Solved | Uses [[Reference]] and `map` |\n",
                5 + (day * 7 + row * 3) % 50
            );
        }
        out += "\n```python\ndef solve(nums):\n    seen = {}\n    for i, n in enumerate(nums):\n        if n in seen: return seen[n], i\n        seen[target - n] = i\n```\n\n";
        out += "- [ ] Review the edge cases\n- [x] Write the explanation **in my own words** with ==highlights==\n\n> [!tip] Pattern\n> When the array is sorted, try two pointers before a hash map.\n\n";
    }
    out
}

/// Adds the tabs, in the background, to Welcome's group; returns them in
/// strip order.
async fn add_tabs(run: &Run, cx: &mut AsyncApp) -> Option<(String, Vec<Tab>)> {
    let vault = run.read(cx, |ws, _| ws.vault.clone());
    let scratch = vault.starts_with(std::env::temp_dir()) || vault.starts_with("/tmp") || vault.starts_with("/private/tmp");
    let mut files: Vec<(String, &str)> = Vec::new();
    let generated = vault.join("Coding Practice Log 1.md").is_file();
    if generated {
        for i in 1..=6 {
            files.push((format!("Coding Practice Log {i}.md"), "note"));
        }
        for name in ["Algorithms.md", "Data Structures.md", "Area 05/Note 0512.md", "Area 20/Note 2003.md"] {
            files.push((name.to_owned(), "note"));
        }
    } else if scratch {
        for name in ["Coding Practice Log.md", "Coding Practice Log 2.md"] {
            if !vault.join(name).exists() {
                let _ = std::fs::write(vault.join(name), practice_log(name.trim_end_matches(".md")));
            }
            files.push((name.to_owned(), "note"));
        }
        files.push(("Practice.md".into(), "note"));
        files.push(("Reference.md".into(), "note"));
    }
    for (name, kind) in [("Reading.pdf", "pdf"), ("Book.epub", "epub")] {
        if vault.join(name).is_file() {
            files.push((name.to_owned(), kind));
        }
    }
    let mut out = None;
    run.act(cx, |ws, window, cx| {
        let Some(group) = note_group(ws, "Welcome") else { return };
        let mut tabs = Vec::new();
        for (name, kind) in &files {
            let pane = match *kind {
                "note" => PaneDescriptor::note(name, true),
                other => PaneDescriptor { resource: Some(name.clone()), ..PaneDescriptor::new(other) },
            };
            let id = ws.add(pane, Some(&group), None, true, window, cx);
            tabs.push(Tab { id, kind: (*kind).to_owned(), name: name.clone() });
        }
        let url = ws.default_url.clone();
        let id = ws.add(PaneDescriptor::browser(&url), Some(&group), None, true, window, cx);
        tabs.push(Tab { id, kind: "browser".into(), name: url });
        ws.toggle_maximize(&group, window, cx);
        out = Some((group, tabs));
    });
    run.settle(80, cx).await;
    out
}

/// Presses `tab`'s tab (or, if its strip scrolled it away, activates it),
/// then draws frames until its contents are complete.
async fn switch(run: &Run, group: &str, tab: &Tab, cx: &mut AsyncApp) -> Switch {
    let at = run.read(cx, |ws, _| ws.tab_center(&tab.id));
    let started = Instant::now();
    match at {
        Some((x, y)) => run.mouse(mac::MouseKind::Down, x, y),
        None => run.act(cx, |ws, window, cx| ws.activate(&tab.id, true, window, cx)),
    }
    let handled = ms(started);
    run.draw();
    let swap = ms(started);
    let (active, ready_at_swap) = run.read(cx, |ws, cx| {
        // Its tab is active and its pane drawn (the view itself may follow).
        let active = ws.layout.group(group).and_then(|g| g.active_view.as_deref()) == Some(tab.id.as_str());
        (active, ready(ws, &tab.id, cx))
    });
    if let Some((x, y)) = at {
        run.mouse(mac::MouseKind::Up, x, y);
    }
    let mut longest = swap;
    let mut last = Instant::now();
    let mut content = swap;
    if !ready_at_swap {
        let limit = Instant::now() + Duration::from_secs(6);
        loop {
            run.nudge(cx);
            run.draw();
            longest = gap(longest, ms(last));
            last = Instant::now();
            if run.read(cx, |ws, cx| ready(ws, &tab.id, cx)) || Instant::now() > limit {
                content = ms(started);
                break;
            }
            run.wait(8, cx).await;
        }
    }
    // Let follow-up work (a second layout, images) land before the next.
    for _ in 0..3 {
        run.nudge(cx);
        run.draw();
        longest = gap(longest, ms(last));
        last = Instant::now();
        run.wait(8, cx).await;
    }
    Switch { handled, swap, content, longest, active, ready_at_swap }
}

fn log_switch(case: &str, tab: &Tab, s: &Switch) {
    log::info!(
        "tabs: {case} {} {}: press handled {:.1} ms, swap frame {:.1} ms, contents {:.1} ms{}, longest frame gap {:.1} ms",
        tab.kind,
        tab.name,
        s.handled,
        s.swap,
        s.content,
        if s.ready_at_swap { " (in the swap frame)" } else { "" },
        s.longest
    );
}

fn summary(case: &str, switches: &[(Tab, Switch)]) {
    percentiles(&format!("tabs {case} swap"), switches.iter().map(|(_, s)| s.swap).collect());
    percentiles(&format!("tabs {case} contents"), switches.iter().map(|(_, s)| s.content).collect());
    percentiles(&format!("tabs {case} press handling"), switches.iter().map(|(_, s)| s.handled).collect());
}

pub(super) async fn tab_switch(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let Some((group, tabs)) = add_tabs(run, cx).await else {
        check.ok("tab switch: tabs added", false, "no note group");
        return;
    };
    log::info!("tabs: {} tabs in the note group ({})", tabs.len() + 1, tabs.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>().join(", "));
    if let Some(seconds) = std::env::var("NOTOLIBRA_TABS_LOOP").ok().and_then(|s| s.parse::<u64>().ok()) {
        sample_loop(run, &group, &tabs, seconds, cx).await;
        return;
    }
    let mounted = run.read(cx, |ws, _| tabs.iter().filter(|t| ws.contents.contains_key(&t.id)).count());
    check.ok("background tabs wait to be shown", mounted == 0, format!("{mounted} mounted"));

    // Never shown.
    let mut cold = Vec::new();
    for tab in &tabs {
        let s = switch(run, &group, tab, cx).await;
        log_switch("cold", tab, &s);
        cold.push((tab.clone(), s));
    }
    summary("cold", &cold);
    memory("with every tab shown once");
    let late: Vec<String> =
        cold.iter().filter(|(_, s)| !s.active || s.swap > SWAP_MS).map(|(t, s)| format!("{} {:.1} ms", t.name, s.swap)).collect();
    check.ok("a cold tab is shown within a frame", late.is_empty(), late.join(", "));
    let blocked: Vec<String> =
        cold.iter().filter(|(_, s)| s.longest > LOADING_GAP_MS).map(|(t, s)| format!("{} {:.1} ms", t.name, s.longest)).collect();
    check.ok("a cold tab loads without blocking frames", blocked.is_empty(), blocked.join(", "));

    // Shown a moment ago: back and forth between the last two.
    let mut warm = Vec::new();
    let pair = [tabs[tabs.len().saturating_sub(3)].clone(), tabs[tabs.len().saturating_sub(4)].clone()];
    for round in 0..6 {
        let tab = &pair[round % 2];
        let s = switch(run, &group, tab, cx).await;
        log_switch("warm", tab, &s);
        warm.push((tab.clone(), s));
    }
    summary("warm", &warm);
    let slow: Vec<String> = warm
        .iter()
        .filter(|(_, s)| !s.ready_at_swap || s.swap > SWAP_MS)
        .map(|(t, s)| format!("{} {:.1} ms{}", t.name, s.swap, if s.ready_at_swap { "" } else { " (contents later)" }))
        .collect();
    check.ok("a recent tab shows its contents in the swap frame", slow.is_empty(), slow.join(", "));

    // Shown once, then hidden a while: nothing is unloaded meanwhile.
    run.wait(4000, cx).await;
    let kept = run.read(cx, |ws, _| tabs.iter().filter(|t| ws.contents.contains_key(&t.id)).count());
    check.ok("hidden tabs keep their views", kept == tabs.len(), format!("{kept} of {}", tabs.len()));
    let mut later = Vec::new();
    for tab in &tabs {
        let s = switch(run, &group, tab, cx).await;
        log_switch("after a while", tab, &s);
        later.push((tab.clone(), s));
    }
    summary("after a while", &later);
    let slow: Vec<String> = later
        .iter()
        .filter(|(_, s)| !s.ready_at_swap || s.swap > SWAP_MS)
        .map(|(t, s)| format!("{} {:.1} ms{}", t.name, s.swap, if s.ready_at_swap { "" } else { " (contents later)" }))
        .collect();
    check.ok("a tab hidden a while shows its contents in the swap frame", slow.is_empty(), slow.join(", "));

    // ⌃1 (the first tab), ⌃Tab (the next), ⌃⇧Tab (back, wrapping) and ⌃9
    // (the last). ⌃-numbers go through the application, as a real key press
    // arrives; AppKit keeps a synthetic ⌃Tab for an off-screen window's key
    // view loop, so it goes through gpui's dispatch.
    let views = run.read(cx, |ws, _| ws.layout.group(&group).map(|g| g.views.clone()).unwrap_or_default());
    let ctrl = mac::CTRL;
    let mut keys = |label: &str, code: u16, text: &str, modifiers: usize, want: Option<&String>, cx: &mut AsyncApp| {
        if text == "\t" {
            let stroke = if modifiers & mac::SHIFT != 0 { "ctrl-shift-tab" } else { "ctrl-tab" };
            let _ = run.window.update(cx, |_, window, cx| window.dispatch_keystroke(Keystroke::parse(stroke).unwrap(), cx));
        } else {
            mac::post_app_key(run.ns(), code, text, modifiers);
        }
        run.draw();
        let now = run.read(cx, |ws, _| ws.layout.group(&group).and_then(|g| g.active_view.clone()));
        let title = run.read(cx, |ws, _| now.as_ref().map(|id| ws.title(id).title.to_string()));
        check.ok(label, now.is_some() && now.as_ref() == want, format!("{title:?}"));
    };
    keys("⌃1 shows the first tab", 18, "1", ctrl, views.first(), cx);
    keys("⌃Tab shows the next tab", 48, "\t", 0, views.get(1), cx);
    keys("⌃⇧Tab shows the previous tab", 48, "\t", mac::SHIFT, views.first(), cx);
    keys("⌃⇧Tab wraps to the last tab", 48, "\t", mac::SHIFT, views.last(), cx);
    keys("⌃9 shows the last tab", 25, "9", ctrl, views.last(), cx);
    keys("⌃Tab wraps to the first tab", 48, "\t", 0, views.first(), cx);
    run.act(cx, |ws, window, cx| {
        if ws.maximized.is_some() {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.settle(80, cx).await;
}

/// Switches to freshly unmounted tabs for `seconds`, for `sample`.
async fn sample_loop(run: &Run, group: &str, tabs: &[Tab], seconds: u64, cx: &mut AsyncApp) {
    log::info!("tabs: switching cold for {seconds} s (pid {})", std::process::id());
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut swaps = Vec::new();
    let mut at = 0;
    while Instant::now() < until {
        let tab = &tabs[at % tabs.len()];
        at += 1;
        if tab.kind == "browser" {
            continue;
        }
        run.act(cx, |ws, _, cx| {
            ws.unmount(&tab.id, cx);
        });
        let s = switch(run, group, tab, cx).await;
        swaps.push(s.swap);
    }
    percentiles("tabs loop swap", swaps);
}

/// Memory in MB: the malloc heap in use (what views hold; exact) and the
/// process's physical footprint (what Activity Monitor shows; it also
/// counts graphics memory and lags frees).
pub(super) fn footprint_mb() -> (f64, f64) {
    #[repr(C)]
    #[derive(Default)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    }
    // SAFETY: plain libc calls on this process.
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        let mut stats = MallocStatistics::default();
        malloc_zone_statistics(std::ptr::null_mut(), &mut stats);
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let result =
            libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut libc::rusage_info_t);
        let footprint = if result == 0 { info.ri_phys_footprint as f64 / 1_048_576. } else { 0. };
        (stats.size_in_use as f64 / 1_048_576., footprint)
    }
}

fn memory(label: &str) -> f64 {
    let (heap, footprint) = footprint_mb();
    log::info!("tabs: memory {label}: heap {heap:.1} MB in use, footprint {footprint:.0} MB");
    heap
}

/// `NOTOLIBRA_TABS_FOOTPRINT=<dir>`: the `footprint` tool's breakdown of
/// this process at a point, for finding what holds memory.
fn footprint_breakdown(label: &str) {
    let Some(dir) = std::env::var_os("NOTOLIBRA_TABS_FOOTPRINT") else { return };
    let out = std::path::Path::new(&dir).join(format!("footprint-{label}.txt"));
    if let Ok(output) = std::process::Command::new("/usr/bin/footprint").arg("-p").arg(std::process::id().to_string()).output() {
        let _ = std::fs::write(&out, output.stdout);
        log::info!("tabs: footprint at {label} in {}", out.display());
    }
}

/// A view's place, to compare before unloading and after reloading.
#[derive(Debug, PartialEq)]
enum Place {
    Note(f32, u32, u32, Vec<usize>),
    Pdf(usize),
    Epub(String),
    Browser(i64),
    Other,
}

fn place(ws: &PaneWorkspace, id: &str, cx: &App) -> Option<Place> {
    Some(match ws.contents.get(id)? {
        PaneContent::Note(note) => {
            let (scroll, anchor, head, folds) = note.read(cx).editor().read(cx).view_state();
            Place::Note(f32::from(scroll).round(), anchor, head, folds)
        }
        PaneContent::Pdf(pdf) => Place::Pdf(pdf.read(cx).page()),
        PaneContent::Epub(epub) => Place::Epub(epub.read(cx).current().map(|s| s.info.cfi.clone()).unwrap_or_default()),
        PaneContent::Browser(browser) => Place::Browser(browser.read(cx).scroll_metrics().map_or(-1, |m| m.top.round() as i64)),
        _ => Place::Other,
    })
}

/// `NOTOLIBRA_PANES_TEST=unload`: tab unloading on a fake clock. Hidden tabs
/// unload once the setting's time has passed since they were last seen,
/// not before; a recently seen tab, the visible one and a note with
/// unsaved edits stay; memory before and after; switching back is shown in
/// the swap frame and returns each view to its place (a note's scroll,
/// selection and folds, a PDF's page, a book's position, a page's scroll);
/// memory pressure unloads early.
pub(super) async fn unload(run: &Run, check: &mut Check, cx: &mut AsyncApp) {
    let Some((group, tabs)) = add_tabs(run, cx).await else {
        check.ok("unload: tabs added", false, "no note group");
        return;
    };
    run.act(cx, |ws, _, _| ws.lifecycle.minutes = Some(30));
    let baseline = memory("before showing the tabs");
    for tab in &tabs {
        switch(run, &group, tab, cx).await;
    }
    // Places to come back to.
    let notes: Vec<&Tab> = tabs.iter().filter(|t| t.kind == "note").collect();
    let (long, dirty) = (notes[0].clone(), notes[notes.len() - 1].clone());
    switch(run, &group, &long, cx).await;
    run.act(cx, |ws, _, cx| {
        if let Some(PaneContent::Note(note)) = ws.contents.get(&long.id) {
            note.read(cx).editor().clone().update(cx, |editor, cx| {
                editor.fold_for_test("Day 2", cx);
                editor.select_for_test(1200, 1230, cx);
                editor.scroll_to_for_test(px(2600.), cx);
            });
        }
    });
    for _ in 0..4 {
        run.nudge(cx);
        run.draw();
        run.wait(16, cx).await;
    }
    for tab in tabs.iter().filter(|t| t.kind != "note") {
        switch(run, &group, tab, cx).await;
        run.act(cx, |ws, _, cx| match ws.contents.get(&tab.id) {
            Some(PaneContent::Pdf(pdf)) => pdf.update(cx, |pdf, cx| pdf.go(5, cx)),
            Some(PaneContent::Epub(epub)) => epub.update(cx, |epub, cx| {
                epub.turn(true, cx);
                epub.turn(true, cx);
            }),
            Some(PaneContent::Browser(browser)) => browser.read(cx).run_script("window.scrollTo(0, 900)"),
            _ => {}
        });
        for _ in 0..30 {
            run.nudge(cx);
            run.draw();
            run.wait(20, cx).await;
        }
    }
    // An edit over a file whose text can't be read any more (not UTF-8):
    // kept unsaved, with the one banner left. (Any readable change on disk
    // merges and saves, `crate::text_files`.)
    switch(run, &group, &dirty, cx).await;
    let dirty_file = run.read(cx, |ws, _| ws.vault.join(&dirty.name));
    let original = std::fs::read_to_string(&dirty_file).unwrap_or_default();
    run.act(cx, |ws, window, cx| {
        if let Some(PaneContent::Note(note)) = ws.contents.get(&dirty.id) {
            note.read(cx).editor().clone().update(cx, |editor, cx| {
                editor.insert_template("An unsaved line.\n", 0, None, window, cx);
            });
        }
    });
    let _ = std::fs::write(&dirty_file, [0xff, 0xfe, b'\n']);
    run.wait(700, cx).await;
    // The visible tab: the first (Welcome).
    let first = run.read(cx, |ws, _| ws.layout.group(&group).and_then(|g| g.views.first().cloned())).unwrap_or_default();
    run.act(cx, |ws, window, cx| ws.activate(&first, false, window, cx));
    run.settle(20, cx).await;
    let before: Vec<(Tab, Option<Place>)> = tabs.iter().map(|t| (t.clone(), run.read(cx, |ws, cx| place(ws, &t.id, cx)))).collect();
    run.wait(2000, cx).await;
    let loaded = memory("with the views loaded");
    footprint_breakdown("loaded");
    let mounted = run.read(cx, |ws, _| ws.contents.len());
    // Each view's handle, to see it released once unloaded.
    let views: Vec<(String, AnyWeakEntity)> = run.read(cx, |ws, _| {
        tabs.iter()
            .filter_map(|t| {
                let weak = match ws.contents.get(&t.id)? {
                    PaneContent::Note(view) => view.downgrade().into(),
                    PaneContent::Pdf(view) => view.downgrade().into(),
                    PaneContent::Epub(view) => view.downgrade().into(),
                    PaneContent::Browser(view) => view.downgrade().into(),
                    _ => return None,
                };
                Some((t.id.clone(), weak))
            })
            .collect()
    });

    // 29 minutes on: nothing yet.
    let count = run.read_mut(cx, |ws, cx| {
        ws.lifecycle.clock_offset += Duration::from_secs(29 * 60);
        ws.check_unloading(cx)
    });
    check.ok("no tab unloads before its time", count == 0, format!("{count} unloaded"));
    // Seen again at 29 minutes: it stays when the others go at 31.
    let recent = tabs[1].clone();
    run.act(cx, |ws, window, cx| ws.activate(&recent.id, false, window, cx));
    run.settle(10, cx).await;
    run.act(cx, |ws, window, cx| ws.activate(&first, false, window, cx));
    run.settle(10, cx).await;
    let unloaded_count = run.read_mut(cx, |ws, cx| {
        ws.lifecycle.clock_offset += Duration::from_secs(2 * 60);
        ws.check_unloading(cx)
    });
    for _ in 0..10 {
        run.nudge(cx);
        run.draw();
        run.wait(30, cx).await;
    }
    let state = run.read(cx, |ws, _| {
        tabs.iter().map(|t| (t.name.clone(), ws.contents.contains_key(&t.id), ws.lifecycle.unloaded.contains(&t.id))).collect::<Vec<_>>()
    });
    let wrong: Vec<String> = state
        .iter()
        .zip(&tabs)
        .filter(|((_, mounted, _), tab)| {
            let should_stay = tab.id == recent.id || tab.id == dirty.id;
            *mounted != should_stay
        })
        .map(|((name, mounted, _), _)| format!("{name} {}", if *mounted { "stayed" } else { "unloaded" }))
        .collect();
    check.ok(
        "hidden tabs unload after the setting's time; recent and unsaved ones stay",
        wrong.is_empty() && unloaded_count > 0,
        format!("{unloaded_count} unloaded; {}", wrong.join(", ")),
    );
    let visible = run.read(cx, |ws, _| ws.contents.contains_key(&first));
    check.ok("the visible tab stays loaded", visible, "unloaded");
    let dimmed = state.iter().filter(|(_, _, dimmed)| *dimmed).count();
    check.ok("unloaded tabs are dimmed", dimmed == unloaded_count, format!("{dimmed} dimmed of {unloaded_count}"));
    let kept: Vec<String> = run.read(cx, |ws, _| {
        views
            .iter()
            .filter(|(id, weak)| ws.lifecycle.unloaded.contains(id) && weak.upgrade().is_some())
            .map(|(id, _)| ws.title(id).title.to_string())
            .collect()
    });
    check.ok("an unloaded tab's view is released", kept.is_empty(), kept.join(", "));
    // Released views' memory goes back to the system within a moment.
    run.wait(2000, cx).await;
    let unloaded_mb = memory("after unloading");
    footprint_breakdown("unloaded");
    log::info!(
        "tabs: heap: {baseline:.1} MB before showing the tabs, {loaded:.1} MB with {mounted} views loaded, {unloaded_mb:.1} MB after unloading {unloaded_count} ({:.1} MB freed)",
        loaded - unloaded_mb
    );

    // Back to each: shown in the swap frame, contents after, in place.
    let mut swaps = Vec::new();
    let mut misplaced = Vec::new();
    for (tab, was) in &before {
        if tab.id == recent.id || tab.id == dirty.id {
            continue;
        }
        let s = switch(run, &group, tab, cx).await;
        // A page's scroll comes back once it has loaded.
        if tab.kind == "browser" {
            for _ in 0..60 {
                run.nudge(cx);
                run.draw();
                run.wait(30, cx).await;
            }
        }
        log_switch("unloaded", tab, &s);
        let now = run.read(cx, |ws, cx| place(ws, &tab.id, cx));
        if now != *was {
            misplaced.push(format!("{} {was:?} → {now:?}", tab.name));
        }
        swaps.push((tab.clone(), s));
    }
    summary("unloaded", &swaps);
    memory("with the views loaded again");
    footprint_breakdown("reloaded");
    let late: Vec<String> =
        swaps.iter().filter(|(_, s)| !s.active || s.swap > SWAP_MS).map(|(t, s)| format!("{} {:.1} ms", t.name, s.swap)).collect();
    check.ok("an unloaded tab is shown within a frame", late.is_empty(), late.join(", "));
    check.ok("a reloaded view is where it was", misplaced.is_empty(), misplaced.join("; "));
    let undimmed = run
        .read(cx, |ws, _| ws.lifecycle.unloaded.is_empty() || ws.lifecycle.unloaded.iter().all(|id| *id == recent.id || *id == dirty.id));
    check.ok("a reloaded tab is no longer dimmed", undimmed, "still dimmed");

    // Memory pressure: everything hidden and unloadable goes at once.
    run.act(cx, |ws, window, cx| ws.activate(&first, false, window, cx));
    run.settle(10, cx).await;
    let relieved = run.read_mut(cx, |ws, cx| ws.relieve_pressure(super::super::lifecycle::Pressure::Critical, cx));
    let left: Vec<String> =
        run.read(cx, |ws, _| tabs.iter().filter(|t| ws.contents.contains_key(&t.id) && t.id != dirty.id).map(|t| t.name.clone()).collect());
    check.ok(
        "critical memory pressure unloads the hidden tabs",
        relieved > 0 && left.is_empty(),
        format!("{relieved} unloaded; left {left:?}"),
    );
    // Never: nothing unloads, however long.
    run.act(cx, |ws, _, _| ws.lifecycle.minutes = Some(0));
    let none = run.read_mut(cx, |ws, cx| {
        ws.lifecycle.clock_offset += Duration::from_secs(24 * 3600);
        ws.check_unloading(cx)
    });
    check.ok("“Never” keeps every tab", none == 0, format!("{none} unloaded"));
    let _ = std::fs::write(&dirty_file, original);
    run.act(cx, |ws, window, cx| {
        ws.lifecycle.minutes = None;
        ws.lifecycle.clock_offset = Duration::ZERO;
        if ws.maximized.is_some() {
            ws.toggle_maximize(&group, window, cx);
        }
    });
    run.settle(80, cx).await;
}

impl Run {
    fn read_mut<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut PaneWorkspace, &mut Context<PaneWorkspace>) -> R) -> R {
        cx.update(|cx| self.workspace.update(cx, f))
    }
}
