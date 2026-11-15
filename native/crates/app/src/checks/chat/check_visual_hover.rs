//! A visual's hover in a chat (`NOTOLIBRA_CHAT_TEST=visualhover`): the
//! fake Codex shows a matrix-product figure whose result cells take `hover`
//! (Macklin's CS231n tutor figure, November 11, 2026: "the hover is very
//! reactive sometimes, but inconsistent"). The pointer sweeps the cells
//! through the window as a mouse reports (a move every 8 ms, a frame every
//! 16 ms), slowly and fast, and after each arrival the check reads both
//! the engine's newest frame and the frame the drawing last painted.

use crate::checks::chat::check::*;
use chat_model::Role;
#[allow(unused_imports)]
use gpui_kit::*;
use serde_json::Value;

const MATMUL: &str = r##"<figure>
<script>
figure({ width: 640, height: 330, controls: 'above' }, f => {
  const cases = {
    'x @ y': { a: 'x', b: 'y', A: [[1, 2], [3, 4]], B: [[5, 6], [7, 8]], sa: '(2, 2)', sb: '(2, 2)', so: '(2, 2)' },
    'x @ v': { a: 'x', b: 'v', A: [[1, 2], [3, 4]], B: [[9], [10]], sa: '(2, 2)', sb: '(2,)', so: '(2,)', vec: true },
    'A @ B': { a: 'A', b: 'B', A: [[1, 2], [3, 4], [5, 6]], B: [[1, 0, 2, 1], [0, 1, 3, 2]], sa: '(3, 2)', sb: '(2, 4)', so: '(3, 4)' },
  };
  const pick = f.choice(Object.keys(cases), { label: 'product' });
  let si = 0, sj = 0;
  return () => {
    const k = cases[pick.value], A = k.A, B = k.B, n = A.length, m = B.length, p = B[0].length;
    const i = Math.min(si, n - 1), j = Math.min(sj, p - 1);
    const out = A.map(r => B[0].map((_, c) => r.reduce((s, v, t) => s + v * B[t][c], 0)));
    const s = 44, gap = 34, x0 = 70, y0 = 44, ox = x0 + m * s + gap, oy = y0 + m * s + gap;
    f.matrix(A, { x: x0, y: oy, cell: s, highlight: [{ row: i, color: 'blue' }] });
    f.matrix(B, { x: ox, y: y0, cell: s, highlight: [{ col: j, color: 'green' }] });
    f.matrix(out, { x: ox, y: oy, cell: s, highlight: [{ cell: [i, j], color: 'orange' }] });
    f.text(x0 + m * s / 2, oy - 14, `${k.a}  ${k.sa}`, { 'text-anchor': 'middle', 'font-size': 13, fill: 'blue', 'font-weight': 600 });
    f.text(ox + p * s / 2, y0 - 14, `${k.b}  ${k.sb}`, { 'text-anchor': 'middle', 'font-size': 13, fill: 'green', 'font-weight': 600 });
    f.text(ox + p * s / 2, oy + n * s + 22, `${k.a} @ ${k.b}  ${k.so}`, { 'text-anchor': 'middle', 'font-size': 13, fill: 'orange', 'font-weight': 600 });
    for (let r = 0; r < n; r++) for (let c = 0; c < p; c++)
      f.rect(ox + c * s, oy + r * s, s, s, { rx: 0, fill: 'ink/0', stroke: 'none', click: () => { si = r; sj = c; }, hover: (hx) => { if (hx != null) { si = r; sj = c; } } });
    const tx = Math.max(ox + p * s + 40, 400), ty = oy + 6;
    const idx = k.vec ? `[${i}]` : `[${i}, ${j}]`;
    f.text(tx, ty, `out${idx} =`, { 'font-size': 14, fill: 'orange', 'font-weight': 600 });
    A[i].forEach((v, t) => {
      const y = ty + 26 + t * 24;
      f.text(tx + 8, y, `${t ? '+' : ' '}`, { 'font-size': 14, fill: 'muted' });
      f.text(tx + 28, y, `${v}`, { 'font-size': 14, fill: 'blue', 'font-weight': 600 });
      f.text(tx + 44, y, '×', { 'font-size': 14, fill: 'muted' });
      f.text(tx + 62, y, `${B[t][j]}`, { 'font-size': 14, fill: 'green', 'font-weight': 600 });
      f.text(tx + 86, y, `= ${v * B[t][j]}`, { 'font-size': 14, fill: 'muted' });
    });
    f.text(tx + 8, ty + 26 + m * 24 + 4, `= ${out[i][j]}`, { 'font-size': 15, fill: 'orange', 'font-weight': 700 });
    f.readout(`<code>${k.a}.shape</code> ${k.sa.replace(/(\d+)\)$/, '<b class="orange">$1</b>)')} @ <code>${k.b}.shape</code> ${k.sb.replace(/^\((\d+)/, '(<b class="orange">$1</b>')} → ${k.so}. The <b class="orange">inner sizes</b> must match: a <b class="blue">row of ${k.a}</b> and a <b class="green">column of ${k.b}</b> each hold ${m} numbers.${k.vec ? ' A 1-D <code>v</code> is used as a column, and the result is 1-D.' : ''}`);
  };
});
</script>
<figcaption>Point at (or click) a cell of the result: it is the <b class="blue">row</b> to its left times the <b class="green">column</b> above it, pair by pair, summed.</figcaption>
</figure>"##;

/// The `out[i, j] =` the frame's shapes show (in a text's spans).
fn shown_cell(shapes: &[Value]) -> Option<String> {
    let all = Value::Array(shapes.to_vec()).to_string();
    let at = all.find("out[")?;
    let rest = &all[at..];
    Some(rest[..rest.find('=')? + 1].to_owned())
}

pub async fn visual_hover_steps(r: &mut Run, pane: &Entity<ChatPane>, cx: &mut AsyncApp) {
    r.d.act(cx, |ws, window, cx| ws.maximize_active(true, window, cx));
    r.d.frames(600, cx).await;
    let hub = cx.update(|cx| pane.read(cx).hub().clone());
    let chat = "c4a1e5a1-0000-4000-8000-0000000000a7";
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Create { id: chat.into(), settings: SettingsPatch { provider: Some(ProviderId::Codex), ..Default::default() } },
                cx,
            )
        })
    });
    pane.update(cx, |pane, cx| pane.open_thread(Some(chat.into()), cx));
    let prompt = format!("TOOL html_render {} REPLY WITH Point at a cell.", json!({ "html": MATMUL, "title": "Matmul" }));
    cx.update(|cx| {
        hub.update(cx, |hub, cx| {
            hub.command(
                Command::Send { thread: chat.into(), client_id: format!("{chat}-u1"), text: prompt, context: Vec::new(), workspace: None },
                cx,
            )
        })
    });
    let idle =
        r.d.until(60_000, cx, |cx| {
            r.record(pane, cx).is_some_and(|t| {
                !t.meta.status.busy() && t.messages.iter().any(|m| m.role == Role::Assistant && m.text.contains("Point at"))
            })
        })
        .await
        .is_some();
    let shown = r
        .record(pane, cx)
        .and_then(|t| t.activities.iter().find_map(|a| a.output.clone().filter(|o| chat_model::visuals::visual_id(o).is_some())));
    let visual = shown.as_deref().and_then(chat_model::visuals::visual_id).map(str::to_owned);
    r.d.ok("the figure is shown", idle && visual.is_some(), format!("{shown:?}"));
    let Some(visual) = visual else { return };
    r.d.frames(600, cx).await;
    pane.update(cx, |pane, cx| pane.scroll_to_end(cx));
    r.d.until(8000, cx, |cx| cx.update(|cx| pane.read(cx).visual_for_test(&visual).is_some_and(|v| v.read(cx).inline_height() > 200.)))
        .await;
    r.d.frames(600, cx).await;
    let Some(view) = cx.update(|cx| pane.read(cx).visual_for_test(&visual)) else {
        r.d.ok("the visual's view", false, "");
        return;
    };
    let frame = |cx: &mut AsyncApp| cx.update(|cx| view.read(cx).explainer_frames_for_test().first().cloned().flatten());
    let Some(first) = frame(cx) else {
        r.d.ok("the figure mounted", false, "");
        return;
    };
    // Its third product, A @ B (3 × 2 times 2 × 4), as a press on its button would choose.
    let choice = first.controls.iter().find_map(|c| match c {
        crate::learn::explainer::engine::Control::Choice { id, .. } => Some(id.clone()),
        _ => None,
    });
    if let Some(choice) = choice {
        view.update(cx, |p, cx| p.explainer_event(0, json!({ "k": "choose", "control": choice, "value": "A @ B" }), cx));
    }
    r.d.frames(300, cx).await;
    let Some(first) = frame(cx) else { return };
    // The result's cells: their hover handles in draw order (row by row, 4 a row).
    let cells = crate::learn::explainer::paint::target_centres(&first.shapes, "hover");
    let placed = cx.update(|cx| view.read(cx).explainer.as_ref().and_then(|e| e.live.drawings.borrow().get(&0).copied()));
    r.d.ok(
        "the 12 result cells take hover and the drawing is placed",
        cells.len() == 12 && placed.is_some(),
        format!("{} cells, {placed:?}", cells.len()),
    );
    let Some((origin, scale)) = placed else { return };
    let to_window = |x: f32, y: f32| point(origin.x + px(x * scale), origin.y + px(y * scale));
    let state = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            let pane = view.read(cx);
            let newest = pane.explainer_frames_for_test().first().cloned().flatten();
            let painted = pane.explainer.as_ref().and_then(|e| e.live.painted.borrow().get(&0).copied());
            let newest_ptr = newest.as_ref().map(|f| std::rc::Rc::as_ptr(&f.shapes) as usize);
            (newest.as_ref().and_then(|f| shown_cell(&f.shapes)), painted.is_some() && painted == newest_ptr)
        })
    };
    let modifiers = Modifiers::default();
    let mut tick = 0usize;
    // A move every 8 ms; a frame every other move (a 60 Hz display under a 120 Hz mouse).
    let mut move_to = async |d: &Driver, at: Point<Pixels>, cx: &mut AsyncApp| {
        d.with_window(cx, |window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
        });
        tick += 1;
        if tick % 2 == 0 {
            d.draw();
        }
        d.wait(8, cx).await;
    };
    // Paths through the cells: along each row and back, then a diagonal zig-zag.
    let order: Vec<usize> = vec![0, 1, 2, 3, 7, 6, 5, 4, 8, 9, 10, 11, 6, 1, 4, 9, 2, 7, 10, 5, 0];
    for (label, steps, rest) in [("slow", 12usize, 250u64), ("fast", 3, 0)] {
        let (mut engine_misses, mut paint_misses, mut settled_misses) = (Vec::new(), Vec::new(), Vec::new());
        let mut from = (cells[order[0]].1, cells[order[0]].2 - 60.);
        for &cell in &order {
            let to = (cells[cell].1, cells[cell].2);
            for s in 1..=steps {
                let t = s as f32 / steps as f32;
                move_to(&r.d, to_window(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), cx).await;
            }
            let want = format!("out[{}, {}] =", cell / 4, cell % 4);
            // Right after the arrival's frame.
            r.d.draw();
            let (now, painted) = state(cx);
            if now.as_deref() != Some(want.as_str()) {
                engine_misses.push(format!("{want} got {now:?}"));
            } else if !painted {
                paint_misses.push(want.clone());
            }
            if rest > 0 {
                r.d.frames(rest, cx).await;
                let (now, painted) = state(cx);
                if now.as_deref() != Some(want.as_str()) || !painted {
                    settled_misses.push(format!("{want} got {now:?} painted {painted}"));
                }
            }
            from = to;
        }
        r.d.frames(200, cx).await;
        let last = format!("out[{}, {}] =", order[order.len() - 1] / 4, order[order.len() - 1] % 4);
        let (end, end_painted) = state(cx);
        log::info!(
            "chat: visual hover ({label}): engine missed {} of {}, painted late {}, settled wrong {}: {engine_misses:?} {paint_misses:?} {settled_misses:?}",
            engine_misses.len(),
            order.len(),
            paint_misses.len(),
            settled_misses.len()
        );
        r.d.ok(
            &format!("{label} sweep: every cell the pointer reaches is the figure's at once, painted, and still once the pointer rests"),
            engine_misses.is_empty()
                && paint_misses.is_empty()
                && settled_misses.is_empty()
                && end.as_deref() == Some(last.as_str())
                && end_painted,
            format!("engine {engine_misses:?}; paint {paint_misses:?}; settled {settled_misses:?}; end {end:?} painted {end_painted}"),
        );
    }
}
