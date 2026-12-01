//! `NOTOLIBRA_CODE_TEST=notebook-keys`: a notebook's keys through real key
//! events in the hidden window, in regular mode and in Vim mode, and its
//! scrolled outputs following their end (docs/code.md → Notebook keys).

use crate::checks::code::check::*;
use crate::code::notebook::NotebookView;
use editor_core::vim::Mode as VimMode;
#[allow(unused_imports)]
use gpui_kit::*;

/// A Markdown cell and three code cells.
pub const KEYS_NOTEBOOK: &str = r##"{
 "cells": [
  {"cell_type": "markdown", "id": "bb000001", "metadata": {}, "source": ["# Keys"]},
  {"cell_type": "code", "execution_count": null, "id": "bb000002", "metadata": {}, "outputs": [], "source": ["a = 1"]},
  {"cell_type": "code", "execution_count": null, "id": "bb000003", "metadata": {}, "outputs": [], "source": ["b = 2"]},
  {"cell_type": "code", "execution_count": null, "id": "bb000004", "metadata": {}, "outputs": [], "source": ["c = 3"]}
 ],
 "metadata": {"kernelspec": {"display_name": "Python 3 (ipykernel)", "language": "python", "name": "python3"}},
 "nbformat": 4,
 "nbformat_minor": 5
}
"##;

const ESC: (u16, &str) = (53, "\u{1b}");
const ENTER: (u16, &str) = (36, "\r");
const UP: (u16, &str) = (126, "\u{F700}");
const DOWN: (u16, &str) = (125, "\u{F701}");

struct Nb<'a> {
    run: &'a Run,
    view: Entity<NotebookView>,
}

impl Nb<'_> {
    /// (active cell, selection, command mode).
    fn state(&self, cx: &mut AsyncApp) -> (Option<usize>, std::ops::Range<usize>, bool) {
        let view = self.view.clone();
        self.run.d.with_window(cx, |window, cx| view.read(cx).keys_state_for_test(window)).unwrap_or((None, 0..0, false))
    }

    fn shape(&self, cx: &mut AsyncApp) -> Vec<String> {
        cx.update(|cx| self.view.read(cx).notebook().cells.iter().map(|c| format!("{}:{}", c.kind.name(), c.source)).collect())
    }

    fn len(&self, cx: &mut AsyncApp) -> usize {
        cx.update(|cx| self.view.read(cx).notebook().cells.len())
    }

    fn editor(&self, index: usize, cx: &mut AsyncApp) -> Option<Entity<CodeEditor>> {
        cx.update(|cx| self.view.read(cx).cell_editor_for_test(index))
    }

    /// Whether cell `index`'s editor has the keys.
    fn editing(&self, index: usize, cx: &mut AsyncApp) -> bool {
        let Some(editor) = self.editor(index, cx) else { return false };
        self.run.d.with_window(cx, |window, cx| editor.read(cx).focus_handle(cx).is_focused(window)).unwrap_or(false)
    }

    fn vim(&self, index: usize, cx: &mut AsyncApp) -> Option<VimMode> {
        let editor = self.editor(index, cx)?;
        cx.update(|cx| editor.read(cx).vim_mode_for_test())
    }

    /// Focuses cell `index`'s editor with the caret at its end.
    fn into_cell(&self, index: usize, cx: &mut AsyncApp) {
        let Some(editor) = self.editor(index, cx) else { return };
        self.run.d.with_window(cx, |window, cx| {
            window.focus(&editor.read(cx).focus_handle(cx), cx);
            let end = editor.read(cx).text_for_test().len();
            editor.update(cx, |e, cx| e.set_selection_for_test(end, end, cx));
        });
    }

    async fn key(&self, (code, chars): (u16, &str), modifiers: usize, cx: &mut AsyncApp) {
        self.run.d.key(code, chars, modifiers);
        self.run.d.frames(60, cx).await;
    }

    async fn typed(&self, text: &str, cx: &mut AsyncApp) {
        self.run.d.type_text(text);
        self.run.d.frames(80, cx).await;
    }
}

pub(super) async fn notebook_keys(run: &mut Run, cx: &mut AsyncApp) {
    let name = "Notebooks/keys.ipynb";
    let path = run.vault.join(name);
    let _ = std::fs::write(&path, KEYS_NOTEBOOK);
    run.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
    let view = run
        .d
        .until(5000, cx, |cx| {
            run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).notebook().is_some_and(|n| n.read(cx).absolute().ends_with(name))))
        })
        .await
        .and_then(|_| run.code(cx))
        .and_then(|code| cx.update(|cx| code.read(cx).notebook()));
    let Some(view) = view else {
        run.d.ok("the keys notebook opens", false, "no notebook view");
        return;
    };
    run.d.frames(300, cx).await;
    let nb = Nb { run, view: view.clone() };
    let start = nb.shape(cx);
    let mut results: Vec<(String, bool, String)> = Vec::new();
    let mut ok = |name: &str, pass: bool, detail: String| results.push((name.to_owned(), pass, detail));

    // ---- regular mode ----
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    nb.run.d.frames(100, cx).await;
    nb.into_cell(1, cx);
    nb.run.d.frames(100, cx).await;
    nb.key(ESC, 0, cx).await;
    let s = nb.state(cx);
    ok("regular: Escape in a cell enters command mode on it", s.0 == Some(1) && s.2 && !nb.editing(1, cx), format!("{s:?}"));
    nb.typed("j", cx).await;
    let after_j = nb.state(cx).0;
    nb.typed("k", cx).await;
    let after_k = nb.state(cx).0;
    nb.key(DOWN, 0, cx).await;
    let after_down = nb.state(cx).0;
    ok(
        "regular: j, k and ↓ move between cells in command mode",
        after_j == Some(2) && after_k == Some(1) && after_down == Some(2),
        format!("{after_j:?} {after_k:?} {after_down:?}"),
    );
    // `a` inserts above, staying in command mode; `dd` deletes; `z` undoes.
    nb.typed("a", cx).await;
    let (len_a, s_a) = (nb.len(cx), nb.state(cx));
    let new_empty = nb.shape(cx).get(2).cloned();
    ok(
        "regular: a inserts a cell above, in command mode",
        len_a == 5 && s_a.0 == Some(2) && s_a.2 && new_empty.as_deref() == Some("code:"),
        format!("{len_a} {s_a:?} {new_empty:?}"),
    );
    nb.typed("dd", cx).await;
    ok("regular: d d deletes the cell", nb.shape(cx) == start && nb.state(cx).2, format!("{:?}", nb.shape(cx)));
    nb.typed("b", cx).await;
    let below = (nb.len(cx), nb.state(cx).0);
    nb.typed("z", cx).await;
    ok("regular: b inserts below, z undoes it", below == (5, Some(3)) && nb.shape(cx) == start, format!("{below:?} {:?}", nb.shape(cx)));
    nb.typed("dd", cx).await;
    let gone = nb.len(cx);
    nb.typed("z", cx).await;
    ok("regular: z brings a deleted cell back", gone == 3 && nb.shape(cx) == start, format!("{gone} {:?}", nb.shape(cx)));
    // Moving: ⌥↑ and ⌥↓ (VS Code's), from the third cell (`gg` `j` `j`).
    nb.typed("ggjj", cx).await;
    let active = nb.state(cx).0;
    nb.key(UP, ALT, cx).await;
    let moved = nb.shape(cx);
    let moved_active = nb.state(cx).0;
    nb.key(DOWN, ALT, cx).await;
    ok(
        "regular: ⌥↑ moves the cell up and ⌥↓ back, the selection with it",
        active == Some(2) && moved.get(1).map(String::as_str) == Some("code:b = 2") && moved_active == Some(1) && nb.shape(cx) == start,
        format!("{active:?} {moved:?} {moved_active:?} {:?}", nb.shape(cx)),
    );
    // The cell's type: m, then y.
    nb.typed("m", cx).await;
    let markdown = nb.shape(cx).get(2).cloned();
    nb.typed("y", cx).await;
    ok(
        "regular: m makes the cell Markdown, y code again",
        markdown.as_deref() == Some("markdown:b = 2") && nb.shape(cx) == start,
        format!("{markdown:?} {:?}", nb.shape(cx)),
    );
    // Enter edits, Escape leaves.
    nb.key(ENTER, 0, cx).await;
    let editing = nb.editing(2, cx) && !nb.state(cx).2;
    nb.key(ESC, 0, cx).await;
    ok(
        "regular: Enter edits the cell and Escape goes back to command mode",
        editing && nb.state(cx).2,
        format!("{editing} {:?}", nb.state(cx)),
    );
    // ⇧J extends the selection; Escape collapses it.
    nb.key(UP, 0, cx).await;
    nb.typed("J", cx).await;
    let extended = nb.state(cx).1;
    nb.key(ESC, 0, cx).await;
    ok(
        "regular: ⇧J extends the selection, Escape collapses it",
        extended == (1..3) && nb.state(cx).1.len() == 1,
        format!("{extended:?} {:?}", nb.state(cx)),
    );
    // `o` hides and shows outputs (kept as JupyterLab does).
    let hidden_flag = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            view.read(cx)
                .notebook()
                .cells
                .get(2)
                .and_then(|c| c.metadata.get("jupyter"))
                .and_then(|j| j.get("outputs_hidden"))
                .and_then(|h| h.as_bool())
                .unwrap_or(false)
        })
    };
    nb.typed("o", cx).await;
    let hid = hidden_flag(cx);
    nb.typed("o", cx).await;
    ok("regular: o hides the cell's outputs and shows them again", hid && !hidden_flag(cx), format!("{hid}"));
    // ⇧↵ in command mode runs the cell and selects the next.
    nb.key(ENTER, SHIFT, cx).await;
    let s = nb.state(cx);
    ok("regular: ⇧↵ in command mode runs the cell and moves to the next, in command mode", s.0 == Some(3) && s.2, format!("{s:?}"));

    // ---- Vim mode ----
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    nb.run.d.frames(200, cx).await;
    nb.into_cell(1, cx);
    nb.run.d.frames(100, cx).await;
    nb.typed("i", cx).await;
    let insert = nb.vim(1, cx);
    nb.key(ESC, 0, cx).await;
    let normal = (nb.vim(1, cx), nb.editing(1, cx));
    nb.key(ESC, 0, cx).await;
    let s = nb.state(cx);
    ok(
        "vim: Escape in insert goes to the cell's normal mode, a second Escape to command mode",
        insert == Some(VimMode::Insert) && normal == (Some(VimMode::Normal), true) && s.2 && s.0 == Some(1),
        format!("{insert:?} {normal:?} {s:?}"),
    );
    nb.typed("j", cx).await;
    let j = nb.state(cx).0;
    nb.typed("k", cx).await;
    ok("vim: j and k move between cells in command mode", j == Some(2) && nb.state(cx).0 == Some(1), format!("{j:?} {:?}", nb.state(cx)));
    // `x` is Jupyter's cut here, not the workspace's close-tab.
    nb.typed("x", cx).await;
    let tab = nb.run.code(cx);
    let cut = (nb.len(cx), tab.is_some_and(|c| cx.update(|cx| c.read(cx).notebook().is_some_and(|n| n == view))));
    nb.typed("u", cx).await;
    ok(
        "vim: x cuts the cell (the tab stays) and u undoes it",
        cut == (3, true) && nb.shape(cx) == start,
        format!("{cut:?} {:?}", nb.shape(cx)),
    );
    nb.typed("dd", cx).await;
    let deleted = nb.len(cx);
    nb.typed("z", cx).await;
    ok("vim: d d deletes and z undoes", deleted == 3 && nb.shape(cx) == start, format!("{deleted} {:?}", nb.shape(cx)));
    nb.typed("]e", cx).await;
    let moved = nb.shape(cx).get(2).cloned();
    nb.typed("[e", cx).await;
    ok(
        "vim: ]e and [e move the cell down and up",
        moved.as_deref() == Some("code:a = 1") && nb.shape(cx) == start,
        format!("{moved:?} {:?}", nb.shape(cx)),
    );
    nb.typed("m", cx).await;
    let md = nb.shape(cx).get(1).cloned();
    nb.typed("y", cx).await;
    ok("vim: m and y change the cell's type", md.as_deref() == Some("markdown:a = 1") && nb.shape(cx) == start, format!("{md:?}"));
    // `i` edits the cell in insert mode.
    nb.typed("i", cx).await;
    let edit_insert = (nb.editing(1, cx), nb.vim(1, cx));
    nb.key(ESC, 0, cx).await;
    ok("vim: i in command mode edits the cell in insert mode", edit_insert == (true, Some(VimMode::Insert)), format!("{edit_insert:?}"));
    // `j` and `k` at a cell's edges cross into the next and previous cells.
    let crossed_down = {
        nb.typed("j", cx).await;
        (nb.editing(2, cx), nb.state(cx))
    };
    // A cell entered for the first time is in normal mode, so a second `j`
    // moves on rather than typing.
    let first_entry = nb.vim(2, cx);
    nb.typed("j", cx).await;
    let onward = (nb.editing(3, cx), nb.vim(3, cx), nb.shape(cx) == start);
    nb.typed("k", cx).await;
    nb.typed("k", cx).await;
    let crossed_up = (nb.editing(1, cx), nb.state(cx));
    ok(
        "vim: j on a cell's last line goes into the next cell, k on its first line back",
        crossed_down.0 && crossed_down.1.0 == Some(2) && !crossed_down.1.2 && crossed_up.0 && crossed_up.1.0 == Some(1),
        format!("{crossed_down:?} {crossed_up:?}"),
    );
    ok(
        "vim: a cell entered with j for the first time is in normal mode, and j goes on",
        first_entry == Some(VimMode::Normal) && onward == (true, Some(VimMode::Normal), true),
        format!("{first_entry:?} {onward:?} {:?}", nb.shape(cx)),
    );
    // `k` from the first code cell: the rendered Markdown above is selected in command mode.
    nb.typed("k", cx).await;
    let s = nb.state(cx);
    ok("vim: k into a rendered Markdown cell selects it in command mode", s.0 == Some(0) && s.2, format!("{s:?}"));
    nb.run.d.shot("notebook-command-mode", None, cx).await;
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    nb.run.d.frames(100, cx).await;

    for (name, pass, detail) in results {
        run.d.ok(&name, pass, detail);
    }
    autoscroll(run, &view, cx).await;
    flood(run, &view, cx).await;
    long_crossing(run, cx).await;
}

/// A notebook opened in Vim mode, longer than the pane: `j` from a cell's
/// normal mode walks down through cells never on screen before, each in
/// normal mode, and types nothing (Macklin, November 9, 2026: a cell entered
/// for the first time was in insert, so the next `j` typed).
async fn long_crossing(run: &mut Run, cx: &mut AsyncApp) {
    let cells: Vec<String> = (0..24)
        .map(|i| format!(r#"{{"cell_type": "code", "execution_count": null, "id": "cc{i:06}", "metadata": {{}}, "outputs": [{{"name": "stdout", "output_type": "stream", "text": ["out {i}\n", "more {i}\n"]}}, {{"data": {{"text/plain": ["{{'a': {i}}}"]}}, "execution_count": {i}, "metadata": {{}}, "output_type": "execute_result"}}], "source": ["x{i} = {i}\n", "y{i} = {i}\n", "z{i} = {i}"]}}"#))
        .collect();
    let json = format!(
        r#"{{"cells": [{}], "metadata": {{"kernelspec": {{"display_name": "Python 3 (ipykernel)", "language": "python", "name": "python3"}}}}, "nbformat": 4, "nbformat_minor": 5}}"#,
        cells.join(",\n")
    );
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Vim, cx));
    run.d.frames(100, cx).await;
    let name = "Notebooks/long.ipynb";
    let path = run.vault.join(name);
    let _ = std::fs::write(&path, json);
    run.d.act(cx, |ws, window, cx| ws.open_file(&path, true, window, cx));
    let view = run
        .d
        .until(5000, cx, |cx| {
            run.code(cx).is_some_and(|code| cx.update(|cx| code.read(cx).notebook().is_some_and(|n| n.read(cx).absolute().ends_with(name))))
        })
        .await
        .and_then(|_| run.code(cx))
        .and_then(|code| cx.update(|cx| code.read(cx).notebook()));
    let Some(view) = view else {
        run.d.ok("the long notebook opens", false, "no notebook view");
        return;
    };
    run.d.frames(300, cx).await;
    let nb = Nb { run, view };
    let start = nb.shape(cx);
    // Every cell has its engine from the start: one without took the
    // platform's text, so a key that reached it before the engine typed.
    let engines: Vec<_> = (0..nb.len(cx)).map(|i| nb.vim(i, cx)).collect();
    let ready = engines.iter().all(|m| *m == Some(VimMode::Normal));
    // A click into the first cell's text, as Macklin enters cells.
    if let Some(editor) = nb.editor(0, cx) {
        let bounds = cx.update(|cx| editor.read(cx).bounds_for_test());
        let at = point(bounds.origin.x + px(60.), bounds.origin.y + px(8.));
        nb.run.d.with_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                cx,
            );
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
    }
    nb.run.d.frames(100, cx).await;
    let clicked = (nb.editing(0, cx), nb.vim(0, cx));
    let mut walk = Vec::new();
    // Three at a time, with no frame between them, as quick typing and
    // key repeat send them.
    for _ in 0..23 {
        nb.typed("jjj", cx).await;
        let at = nb.state(cx).0.unwrap_or(usize::MAX);
        walk.push((at, nb.vim(at, cx)));
    }
    let last = walk.last().copied();
    let all_normal = walk.iter().all(|(_, mode)| *mode == Some(VimMode::Normal));
    let untouched = nb.shape(cx) == start;
    let bad: Vec<_> = walk.iter().filter(|(_, m)| *m != Some(VimMode::Normal)).take(5).collect();
    let pass = clicked == (true, Some(VimMode::Normal))
        && ready
        && all_normal
        && untouched
        && last.is_some_and(|(at, _)| at == 23)
        && nb.editing(23, cx);
    let missing = engines.iter().filter(|m| **m != Some(VimMode::Normal)).count();
    let detail = format!(
        "clicked {clicked:?}; cells without a normal-mode engine at open {missing}; last {last:?}; not normal {bad:?}; untouched {untouched}; changed {:?}",
        nb.shape(cx).iter().filter(|c| !start.contains(c)).take(3).collect::<Vec<_>>()
    );
    cx.update(|cx| crate::keymap::set_mode(crate::keymap::Mode::Regular, cx));
    nb.run.d.frames(100, cx).await;
    run.d.ok("vim: j walks down a long notebook through cells never shown, each in normal mode, typing nothing", pass, detail);
}

/// A cell printing over time: its output area stays at its end, lets the
/// wheel pass to the notebook until clicked into (and again after a click
/// outside), lets go when scrolled up, and follows again back at the end.
async fn autoscroll(run: &mut Run, view: &Entity<NotebookView>, cx: &mut AsyncApp) {
    let found = run.d.until(20_000, cx, |cx| cx.update(|cx| view.read(cx).kernels_for_test().is_some())).await.is_some();
    if !found || cx.update(|cx| view.read(cx).kernels_for_test().unwrap_or_default().is_empty()) {
        run.d.skip("a streaming output follows its end", "no Jupyter kernel");
        return;
    }
    let index = run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.add_cell_for_test("pass", window, cx))).unwrap_or(0);
    run.d.with_window(cx, |window, cx| {
        view.update(cx, |v, cx| {
            v.run_source_for_test(
                index,
                "import time\nfor i in range(400):\n    print('line', i, flush=True)\n    time.sleep(0.03)",
                window,
                cx,
            )
        })
    });
    let area = |cx: &mut AsyncApp| cx.update(|cx| view.read(cx).output_scroll_for_test(index));
    // Long enough to scroll.
    let tall = run.d.until(30_000, cx, |cx| area(cx).is_some_and(|(_, _, max, _)| max > 200.)).await.is_some();
    run.d.frames(300, cx).await;
    let pinned = area(cx);
    let at_end = pinned.is_some_and(|(following, scrolled, max, _)| following && (max - scrolled).abs() < 3.);
    run.d.ok("a printing cell's output scrolls in its area and stays at the end", tall && at_end, format!("{pinned:?}"));
    if pinned.is_none() {
        return;
    }
    // A point inside the area as it is now drawn (the notebook may have
    // scrolled it).
    let spot = |cx: &mut AsyncApp| {
        area(cx).map(|(_, _, _, b)| point(b.origin.x + b.size.width / 2., b.origin.y + px(40.))).unwrap_or_default()
    };
    let list = |cx: &mut AsyncApp| cx.update(|cx| view.read(cx).list_scroll_for_test(index));
    let press = |at: Point<Pixels>, run: &Run, cx: &mut AsyncApp| {
        run.d.with_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                cx,
            );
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
                PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }),
                cx,
            );
        });
    };
    let wheel = |dy: f32, run: &Run, cx: &mut AsyncApp| {
        let at = spot(cx);
        run.d.with_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::ScrollWheel(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                }),
                cx,
            );
        });
    };
    // Not clicked into: the wheel passes over the area to the notebook.
    run.d.frames(50, cx).await;
    let (list_before, _) = list(cx);
    wheel(150., run, cx);
    run.d.frames(100, cx).await;
    let passed = area(cx);
    let (list_after, engaged) = list(cx);
    let untouched = !engaged
        && passed.is_some_and(|(following, scrolled, max, _)| following && (max - scrolled).abs() < 3.)
        && ((list_after - list_before).abs() > 1. || list_before < 1.);
    run.d.ok(
        "a wheel over an output not clicked into scrolls the notebook, not the output",
        untouched,
        format!("{passed:?}; notebook {list_before} → {list_after}; engaged {engaged}"),
    );
    // Clicked into, the area takes the wheel.
    let at = spot(cx);
    press(at, run, cx);
    run.d.frames(50, cx).await;
    let (list_before, engaged) = list(cx);
    run.d.ok("a click into an output lets it take the wheel", engaged, format!("at {at:?}"));
    wheel(150., run, cx);
    run.d.frames(100, cx).await;
    let up = area(cx);
    let (list_after, _) = list(cx);
    run.d.ok(
        "a wheel over an output clicked into scrolls the output only",
        up.is_some_and(|(_, scrolled, max, _)| max - scrolled > 100.) && (list_after - list_before).abs() < 1.,
        format!("{up:?}; notebook {list_before} → {list_after}"),
    );
    // More lines arrive; the area stays where it was scrolled to.
    run.d.frames(700, cx).await;
    let later = area(cx);
    let held = matches!((up, later), (Some((false, a, _, _)), Some((false, b, max, _))) if (a - b).abs() < 3. && max - b > 100.);
    run.d.ok("scrolling the output up stops it following as lines arrive", held, format!("{up:?} → {later:?}"));
    run.shot("notebook-output-scrolled-up", cx).await;
    wheel(-100_000., run, cx);
    run.d.frames(100, cx).await;
    let back = area(cx);
    run.d.frames(500, cx).await;
    let following = area(cx);
    let follows = back.is_some_and(|(f, _, _, _)| f)
        && following.is_some_and(|(f, scrolled, max, _)| f && (max - scrolled).abs() < 3.)
        && matches!((back, following), (Some((_, _, m1, _)), Some((_, _, m2, _))) if m2 > m1);
    run.d.ok("scrolling back to the end follows the output again", follows, format!("{back:?} → {following:?}"));
    // A click outside it (the cell's header, above the area) gives the
    // wheel back to the notebook.
    let outside = area(cx).map(|(_, _, _, b)| point(b.origin.x + px(40.), b.origin.y - px(30.))).unwrap_or_default();
    press(outside, run, cx);
    run.d.frames(50, cx).await;
    let before = (area(cx), list(cx).0);
    wheel(150., run, cx);
    run.d.frames(100, cx).await;
    let after = (area(cx), list(cx));
    let released = !after.1.1
        && after.0.is_some_and(|(following, scrolled, max, _)| following && (max - scrolled).abs() < 3.)
        && ((after.1.0 - before.1).abs() > 1. || before.1 < 1.);
    run.d.ok("a click outside an output gives the wheel back to the notebook", released, format!("{before:?} → {after:?}"));
}

/// A cell printing hundreds of thousands of lines: its output keeps its
/// start and end with one line counting the rest, the app keeps drawing,
/// and deleting the cell is quick (Macklin, November 3, 2026: ten million
/// lines lagged the app and deleting the cell hung it).
async fn flood(run: &mut Run, view: &Entity<NotebookView>, cx: &mut AsyncApp) {
    if cx.update(|cx| view.read(cx).kernels_for_test().unwrap_or_default().is_empty()) {
        run.d.skip("a flood of output is trimmed and the cell deletes at once", "no Jupyter kernel");
        return;
    }
    let index = run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.add_cell_for_test("pass", window, cx))).unwrap_or(0);
    run.d.with_window(cx, |window, cx| {
        view.update(cx, |v, cx| v.run_source_for_test(index, "for i in range(300000):\n    print('lots of lines', i)", window, cx))
    });
    let text = |cx: &mut AsyncApp| cx.update(|cx| view.read(cx).stream_text_for_test(index));
    let done = run.d.until(90_000, cx, |cx| text(cx).0.ends_with("lots of lines 299999\n")).await.is_some();
    // The app still draws frames promptly.
    let started = std::time::Instant::now();
    run.d.frames(10, cx).await;
    let frame_ms = started.elapsed().as_millis();
    let (out, cells) = text(cx);
    let kept = out.starts_with("lots of lines 0\n")
        && out.contains(" lines not kept …]\n")
        && out.matches('\n').count() <= notebook::STREAM_HEAD_LINES + notebook::STREAM_TAIL_LINES + 1;
    let started = std::time::Instant::now();
    run.d.with_window(cx, |window, cx| view.update(cx, |v, cx| v.cell_action_for_test("delete", index, window, cx)));
    let delete_ms = started.elapsed().as_millis();
    let (_, after) = text(cx);
    run.d.ok(
        "a flood of output keeps its start and end, the app keeps drawing, and the cell deletes at once",
        done && kept && after == cells - 1 && delete_ms < 1_000,
        format!("done {done}; kept {kept} ({} bytes); frames {frame_ms} ms; delete {delete_ms} ms; cells {cells} → {after}", out.len()),
    );
}
