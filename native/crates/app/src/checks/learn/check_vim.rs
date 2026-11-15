//! The hidden check of Learn by keyboard in Vim mode (docs/keymaps.md →
//! Learn; alone with `NOTOLIBRA_LEARN_TEST=1 NOTOLIBRA_LEARN_ONLY=vim`):
//! the course fixture of `check_course_ui`, driven with real key events.
//!
//! - Regular mode: `f` shows no hints.
//! - `f` labels the controls in view; typing the lesson row's label in the
//!   list opens its course page, a tab's label switches the tab, Escape
//!   cancels, and a letter no label has cancels too.
//! - `j` and `G` scroll the course page; `gg` returns to its top.
//! - On the map: a node's label selects it, as a click does; `h` pans;
//!   `+` `zi` zoom in, `-` out, `0` fits.
//! - `gi` on New lesson focuses the goal field, which then takes typing.
//! - A test: `i` into the answer, Tab ⇧Tab between it and the thinking,
//!   ⌘↵ on to the next question's answer, `n` `N` through the questions.
//!
//! Pictures: `native-learn-window-vim-<today-hints|course-hints|map-hints>.png`.

use super::check_course_ui::{LESSON, folder, look, rescan, with, write_fixture};
use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use crate::learn::pane::Page;
use gpui_kit::*;
use std::path::Path;

/// `NOTOLIBRA_LEARN_ONLY=vim`: only this check runs.
pub fn only() -> bool {
    std::env::var("NOTOLIBRA_LEARN_ONLY").is_ok_and(|v| v == "vim")
}

const ESCAPE: u16 = 53;

async fn keys(d: &Driver, text: &str, cx: &mut AsyncApp) {
    d.type_text(text);
    d.frames(120, cx).await;
}

fn hints(view: &Entity<LearnPane>, cx: &mut AsyncApp) -> Vec<(String, Bounds<Pixels>)> {
    look(view, cx, |p, _| p.hints_for_test()).unwrap_or_default()
}

fn focus_learn(d: &Driver, view: &Entity<LearnPane>, cx: &mut AsyncApp) {
    with(d, view, cx, |p, window, cx| p.focus(window, cx));
    d.draw();
}

/// The targets in view as gpui-fast lists them, for measuring scroll.
fn targets(d: &Driver, view: &Entity<LearnPane>, cx: &mut AsyncApp) -> Vec<Bounds<Pixels>> {
    let within = look(view, cx, |p, _| p.bounds.get());
    d.with_window(cx, |window, _| window.hint_targets(within).into_iter().map(|(b, _, _)| b).collect()).unwrap_or_default()
}

/// How far the page moved: the shift most targets share, each matched to
/// the nearest target of its size and x (0 when nothing moved).
fn moved(before: &[Bounds<Pixels>], after: &[Bounds<Pixels>]) -> Option<f32> {
    let mut counts: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
    for b in before {
        let near = after
            .iter()
            .filter(|a| a.size == b.size && a.origin.x == b.origin.x)
            .map(|a| f32::from(b.origin.y - a.origin.y))
            .min_by(|x, y| x.abs().total_cmp(&y.abs()));
        if let Some(dy) = near {
            *counts.entry(dy.round() as i32).or_default() += 1;
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(dy, _)| dy as f32)
}

pub async fn run(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, cx: &mut AsyncApp) {
    let lesson_path = format!("{}/{LESSON}.md", folder());
    let written = write_fixture(vault);
    rescan(d, view, vault, written, cx).await;
    with(d, view, cx, |p, _, cx| p.show_today(cx));
    d.frames(200, cx).await;
    focus_learn(d, view, cx);

    // ---- regular mode: nothing new ----
    keys(d, "f", cx).await;
    d.ok("learn vim: in regular mode `f` shows no hints", hints(view, cx).is_empty(), format!("{:?}", hints(view, cx)));

    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    d.frames(200, cx).await;
    focus_learn(d, view, cx);

    // ---- Today: the list's rows by their hints ----
    keys(d, "f", cx).await;
    let shown = hints(view, cx);
    d.ok("learn vim: `f` labels the controls in view", shown.len() >= 3, format!("{} hints", shown.len()));
    d.shot("vim-today-hints", None, cx).await;
    // A narrow pane keeps the list in a drawer: its button is the top-left hint.
    let origin = look(view, cx, |p, _| p.bounds.get().origin);
    let docked = look(view, cx, |p, _| p.chrome_for_test().0);
    if !docked {
        let button = shown
            .iter()
            .min_by(|a, b| (a.1.origin.y + a.1.origin.x).partial_cmp(&(b.1.origin.y + b.1.origin.x)).unwrap())
            .map(|h| h.0.clone())
            .unwrap_or_default();
        keys(d, &button, cx).await;
        let open = look(view, cx, |p, _| p.chrome_for_test().0);
        d.ok("learn vim: the lesson list's button by its hint opens the list's drawer", open, "the drawer stays shut");
        keys(d, "f", cx).await;
    }
    let shown = hints(view, cx);
    d.shot("vim-drawer-hints", None, cx).await;
    let lesson_row = shown
        .iter()
        .filter(|(_, b)| b.origin.x - origin.x < px(40.) && b.size.width < px(260.))
        .max_by(|a, b| a.1.origin.y.partial_cmp(&b.1.origin.y).unwrap())
        .cloned();
    match lesson_row {
        Some((label, _)) => {
            keys(d, &label, cx).await;
            let opened = d.until(1500, cx, |cx| look(view, cx, |p, _| p.page == Page::Course(lesson_path.clone()))).await.is_some();
            d.ok(
                "learn vim: typing the lesson row's label opens its course page, as a click does",
                opened && hints(view, cx).is_empty(),
                format!("{:?}", look(view, cx, |p, _| p.page.clone())),
            );
        }
        None => {
            d.ok("learn vim: the lesson list's rows are hinted", false, format!("{shown:?}"));
            d.key(ESCAPE, "\u{1b}", 0);
            with(d, view, cx, |p, _, cx| p.show_course(&lesson_path, cx));
        }
    }
    d.frames(200, cx).await;
    focus_learn(d, view, cx);

    // ---- Escape and a stray letter cancel ----
    keys(d, "f", cx).await;
    let before = hints(view, cx).len();
    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(100, cx).await;
    let page = look(view, cx, |p, _| p.page.clone());
    d.ok(
        "learn vim: Escape takes the hints away and leaves the page",
        before > 0 && hints(view, cx).is_empty() && page == Page::Course(lesson_path.clone()),
        format!("{before} then {:?}", hints(view, cx).len()),
    );
    keys(d, "fz", cx).await;
    d.ok("learn vim: a letter no label has cancels the hints", hints(view, cx).is_empty(), format!("{:?}", hints(view, cx).len()));

    // ---- the course page's tabs ----
    keys(d, "f", cx).await;
    let shown = hints(view, cx);
    d.shot("vim-course-hints", None, cx).await;
    // The tab row: the band holding the most hints side by side.
    let row = shown
        .iter()
        .map(|(_, b)| {
            let mut band: Vec<&(String, Bounds<Pixels>)> = shown
                .iter()
                .filter(|(_, o)| o.size.height < px(48.) && b.size.height < px(48.) && o.origin.y < b.bottom() && b.origin.y < o.bottom())
                .collect();
            band.sort_by(|a, b| a.1.origin.x.partial_cmp(&b.1.origin.x).unwrap());
            band
        })
        .max_by_key(|band| band.len())
        .unwrap_or_default();
    let assignments = crate::learn::course_page::TABS.iter().position(|t| *t == "Assignments").unwrap_or(2);
    if row.len() >= crate::learn::course_page::TABS.len() {
        let label = row[assignments].0.clone();
        keys(d, &label, cx).await;
        let tab = look(view, cx, |p, _| p.chrome_for_test().2);
        d.ok("learn vim: a tab's label switches the course page's tab", tab == assignments, format!("tab {tab}"));
        keys(d, "f", cx).await;
        if let Some(home) = hints(view, cx).into_iter().find(|(_, b)| {
            b.origin.y < row[0].1.bottom() && row[0].1.origin.y < b.bottom() && (b.origin.x - row[0].1.origin.x).abs() < px(3.)
        }) {
            keys(d, &home.0, cx).await;
        } else {
            d.key(ESCAPE, "\u{1b}", 0);
        }
    } else {
        d.ok("learn vim: the course page's tabs are hinted", false, format!("the widest row has {}", row.len()));
        d.key(ESCAPE, "\u{1b}", 0);
    }
    d.frames(150, cx).await;
    focus_learn(d, view, cx);

    // ---- scrolling the page ----
    let top = targets(d, view, cx);
    keys(d, "j", cx).await;
    // The scroll glides (app_core::key_scroll) and lands within 250 ms.
    d.frames(200, cx).await;
    let after_j = targets(d, view, cx);
    let line = moved(&top, &after_j);
    keys(d, "G", cx).await;
    let bottom = targets(d, view, cx);
    let end = moved(&top, &bottom);
    keys(d, "gg", cx).await;
    let back = moved(&top, &targets(d, view, cx));
    d.ok(
        "learn vim: `j` scrolls the page a line (60 pt), `G` to its end and `gg` back to the top",
        line.is_some_and(|l| (l - 60.).abs() < 1.) && end.is_some_and(|e| e > 60.) && back == Some(0.),
        format!("j {line:?}, G {end:?}, gg {back:?}"),
    );

    // ---- the map: nodes by their hints, and panning ----
    with(d, view, cx, |p, window, cx| {
        p.show_lesson(&lesson_path, cx);
        p.focus(window, cx);
    });
    d.frames(1500, cx).await;
    keys(d, "f", cx).await;
    let shown = hints(view, cx);
    let nodes = look(view, cx, |p, cx| p.graph.read(cx).node_points());
    let node_hint = shown
        .iter()
        .find(|(_, b)| nodes.iter().any(|(at, _)| (b.center().x - at.x).abs() < px(1.) && (b.center().y - at.y).abs() < px(1.)))
        .cloned();
    d.shot("vim-map-hints", None, cx).await;
    match node_hint {
        Some((label, _)) => {
            keys(d, &label, cx).await;
            let selected = look(view, cx, |p, _| p.selected.clone());
            d.ok("learn vim: a node's label on the map selects it, as a click does", selected.is_some(), format!("{selected:?}"));
        }
        None => d.ok("learn vim: the map's nodes are hinted", false, format!("{} hints, {} nodes", shown.len(), nodes.len())),
    }
    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(100, cx).await;
    focus_learn(d, view, cx);
    // The map opens near the current skill; `0` fits it all (compared below).
    keys(d, "0", cx).await;
    d.frames(100, cx).await;
    let before = look(view, cx, |p, cx| p.graph.read(cx).node_points());
    keys(d, "h", cx).await;
    d.frames(200, cx).await;
    let after = look(view, cx, |p, cx| p.graph.read(cx).node_points());
    let shift = before.first().zip(after.first()).map(|(a, b)| f32::from(b.0.x - a.0.x));
    d.ok("learn vim: `h` on the map pans it", shift.is_some_and(|s| (s - 40.).abs() < 1.), format!("{shift:?}"));
    let scale = |cx: &mut AsyncApp| look(view, cx, |p, cx| p.graph.read(cx).scale_for_test());
    let start = scale(cx);
    keys(d, "+", cx).await;
    let zoomed_in = scale(cx);
    keys(d, "-", cx).await;
    let zoomed_out = scale(cx);
    keys(d, "zi", cx).await;
    let z_in = scale(cx);
    keys(d, "0", cx).await;
    let fitted = look(view, cx, |p, cx| p.graph.read(cx).node_points());
    d.ok(
        "learn vim: `+` and `zi` zoom the map in, `-` out, `0` fits it",
        (zoomed_in / start - 1.25).abs() < 1e-3
            && (zoomed_out - start).abs() < 1e-3
            && (z_in / start - 1.25).abs() < 1e-3
            && fitted.first().map(|p| p.0) == before.first().map(|p| p.0),
        format!("{start} → + {zoomed_in} → - {zoomed_out} → zi {z_in}; fit {:?} vs {:?}", fitted.first(), before.first()),
    );

    // ---- `gi`: the first text box ----
    with(d, view, cx, |p, window, cx| {
        p.start_new_lesson(window, cx);
        p.focus(window, cx);
    });
    d.frames(200, cx).await;
    keys(d, "gi", cx).await;
    keys(d, "abc", cx).await;
    let goal = look(view, cx, |p, cx| p.draft.as_ref().map(|d| d.goal.read(cx).value().to_string()));
    d.ok(
        "learn vim: `gi` focuses the first text box (New lesson's goal), which takes typing",
        goal.as_deref() == Some("abc"),
        format!("{goal:?}"),
    );

    test_keys(d, view, vault, cx).await;

    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    d.frames(100, cx).await;
}

const TAB: u16 = 48;
const RETURN: u16 = 36;

/// A test by keyboard: `i` into the answer, Tab and ⇧Tab between the
/// answer and the thinking (from a box's normal mode and from the page),
/// ⌘↵ on to the next question's answer, `n` `N` through the questions.
async fn test_keys(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, cx: &mut AsyncApp) {
    use crate::checks::code::check::{CMD, SHIFT};
    let question = |n: usize| {
        format!(
            "## Question {n}\n\n- type: free-response\n- objective: [[Read shapes]]\n- difficulty: 2\n\nSay {n}.\n\n### Answer\n\n{n}.\n\n### Rubric\n\n- Says {n} (1).\n\n### Explanation\n\nIt is {n}.\n\n"
        )
    };
    let questions: String = (1..=3).map(question).collect();
    let quiz = format!("{}/Atoms/Quizzes/Quiz Keys.md", folder());
    let _ = std::fs::write(
        vault.join(&quiz),
        learn::test_atom::new_note(
            learn::test_atom::TestKind::Quiz,
            "Quiz Keys",
            LESSON,
            &[("Read shapes".into(), None)],
            Some(&questions),
        ),
    );
    rescan(d, view, vault, vec![quiz.clone()], cx).await;
    with(d, view, cx, |p, window, cx| {
        p.start_test(&quiz, window, cx);
        p.focus(window, cx);
    });
    d.frames(200, cx).await;
    let at = |cx: &mut AsyncApp| look(view, cx, |p, _| p.test_for_test().map(|t| t.1));
    let focused = |d: &Driver, cx: &mut AsyncApp| with(d, view, cx, |p, window, cx| p.focused_box_for_test(window, cx)).flatten();
    let boxes = |cx: &mut AsyncApp| look(view, cx, |p, cx| p.boxes_for_test(cx)).map(|(t, w, ..)| (t, w.unwrap_or_default()));

    keys(d, "i", cx).await;
    let into = focused(d, cx);
    keys(d, "one", cx).await;
    d.ok(
        "learn vim: `i` on a test goes into the answer box in insert mode, which takes typing",
        into == Some(("answer", true)) && boxes(cx).is_some_and(|b| b.1 == "one"),
        format!("{into:?} {:?}", boxes(cx)),
    );

    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(60, cx).await;
    d.key(TAB, "\t", 0);
    d.frames(60, cx).await;
    let next = focused(d, cx);
    keys(d, "why", cx).await;
    d.ok(
        "learn vim: Tab in the answer's normal mode goes to the thinking box, in insert mode",
        next == Some(("thoughts", true)) && boxes(cx).is_some_and(|b| b.0 == "why" && b.1 == "one"),
        format!("{next:?} {:?}", boxes(cx)),
    );

    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(60, cx).await;
    d.key(TAB, "\t", SHIFT);
    d.frames(60, cx).await;
    let back = focused(d, cx);
    d.ok("learn vim: ⇧Tab goes back to the answer", back.map(|b| b.0) == Some("answer"), format!("{back:?}"));

    d.key(RETURN, "\r", CMD);
    d.frames(150, cx).await;
    let (index, there) = (at(cx), focused(d, cx));
    keys(d, "two", cx).await;
    d.ok(
        "learn vim: ⌘↵ in a box goes to the next question, into its answer box",
        index == Some(1) && there == Some(("answer", true)) && boxes(cx).is_some_and(|b| b.1 == "two"),
        format!("{index:?} {there:?} {:?}", boxes(cx)),
    );

    // New lines in the growing answer box: the text never scrolls up while
    // the box still has room to grow (it used to jump up a frame, then back).
    let mut samples = Vec::new();
    for _ in 0..10 {
        d.key(RETURN, "\r", 0);
        for _ in 0..4 {
            samples.push(look(view, cx, |p, cx| p.answer_scroll_for_test(cx)).unwrap_or((-1., 0., 0.)));
            d.frames(16, cx).await;
        }
        d.type_text("x");
    }
    d.frames(60, cx).await;
    let max = 420.;
    let jumped: Vec<_> = samples.iter().filter(|(scroll, height, _)| *scroll > 0.5 && *height < max - 1.).collect();
    d.ok(
        "learn: a new line in the answer box never scrolls its text up while the box can still grow",
        jumped.is_empty() && samples.iter().all(|s| s.0 >= 0.),
        format!("{jumped:?} of {samples:?}"),
    );
    // Once it settles the box is as tall as its text: nothing to scroll.
    let settled = look(view, cx, |p, cx| p.answer_scroll_for_test(cx));
    d.ok(
        "learn: the grown answer box fits its text (no scrollbar)",
        settled.is_some_and(|(s, h, c)| s == 0. && c <= h),
        format!("{settled:?}"),
    );
    d.shot("vim-test-answer-lines", None, cx).await;

    // Out to the page: Escape (normal), Escape (the page).
    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(60, cx).await;
    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(60, cx).await;
    let on_page = focused(d, cx).is_none() && at(cx) == Some(1);
    keys(d, "N", cx).await;
    let previous = at(cx);
    keys(d, "n", cx).await;
    let again = at(cx);
    d.ok(
        "learn vim: `N` and `n` on the page step back and on through the questions",
        on_page && previous == Some(0) && again == Some(1),
        format!("on the page {on_page}, N {previous:?}, n {again:?}"),
    );

    d.key(TAB, "\t", 0);
    d.frames(60, cx).await;
    let from_page = focused(d, cx);
    d.ok("learn: Tab on the page goes to the answer box", from_page == Some(("answer", true)), format!("{from_page:?}"));
    d.shot("vim-test-keys", None, cx).await;
    d.key(ESCAPE, "\u{1b}", 0);
    d.key(ESCAPE, "\u{1b}", 0);
    d.frames(60, cx).await;
    with(d, view, cx, |p, _, cx| p.end_test(cx));
    d.frames(60, cx).await;
}
