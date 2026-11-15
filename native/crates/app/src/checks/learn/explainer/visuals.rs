//! The visual library as agents use it (docs/learn-visuals.md → For the
//! agent), checked in the app (run from the Learn check, `learn::check`):
//!
//! - [`reference`] (`NOTOLIBRA_LEARN_ONLY=reference`): every example of the
//!   reference `visual_format` gives (the core, each topic, the cookbook)
//!   drawn as a chat visual by `html_preview`'s own path, with no problem
//!   and no layout advice;
//! - [`gallery`] (`=charts`): the charts gallery's 74 figures mounted with
//!   no problem and no layout advice, a chart's tooltip in a figure that
//!   draws once and in one that draws again, and what a pointer's move over
//!   a chart of 4 × 2,000 points costs;
//! - [`lints`] (`=lints`): the layout advice quiet on the five fixture
//!   pages and speaking on pages made to be wrong, and `html_preview`'s
//!   film strips;
//! - [`first_use`] (`=case`): the two visuals of the library's first real
//!   use as the tutor wrote them, told what was wrong with each, and the two
//!   it should have made (the reference's own), clean; a figure's other
//!   states pictured, `set`, labels that belong to a 3D scene, and habits
//!   from other libraries answered with the format's way;
//! - [`preview_folder`] (`=preview`, with `NOTOLIBRA_LEARN_PREVIEW=<folder>`):
//!   not a check but a tool for writing visuals: a folder's pages through
//!   `html_preview`, their reports and pictures written beside them.
//!
//! `NOTOLIBRA_LEARN_PICTURES=<folder>` saves what each draws, to look at.

use std::path::{Path, PathBuf};

use gpui_kit::*;
use serde_json::json;

use super::checks::{card_of, drawing_point, flat, frame_at, look, mouse, pictures, place_of, reveal, tool_call, with};
use crate::checks::code::check::Driver;
use crate::learn::LearnPane;
use crate::learn::explainer::agent;

fn pictures_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("NOTOLIBRA_LEARN_PICTURES")?);
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

fn images_of(result: &crate::app_tools::ToolResult) -> Vec<image::RgbaImage> {
    use base64::Engine as _;
    result
        .images
        .iter()
        .filter_map(|i| base64::engine::general_purpose::STANDARD.decode(&i.data).ok())
        .filter_map(|data| image::load_from_memory(&data).ok())
        .map(|i| i.to_rgba8())
        .collect()
}

/// The lines of a report that are layout advice (of the state first pictured, or of another: "- layout (with c0 = max): …").
fn advice(text: &str) -> Vec<String> {
    text.lines().filter(|l| l.trim_start().starts_with("- layout")).map(|l| l.trim().to_owned()).collect()
}

/// Every example of the reference agents read, drawn as `html_preview`
/// draws a chat visual (676 points wide): each figure mounts, nothing is
/// outside the format, and the layout advice has nothing to say. The
/// examples are the built-in documents', or a checkout's while they are
/// being written (`NOTOLIBRA_LEARN_DOCS=<the repository's docs folder>`;
/// `NOTOLIBRA_LEARN_EXAMPLES=<words>` draws only those whose heading or
/// name has the words).
pub async fn reference(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    use learn::explainer::reference::{DOCS, Docs};
    let from_disk = std::env::var_os("NOTOLIBRA_LEARN_DOCS").map(PathBuf::from).and_then(|dir| {
        Some((
            std::fs::read_to_string(dir.join("learn-explainer-format.md")).ok()?,
            std::fs::read_to_string(dir.join("learn-visual-reference.md")).ok()?,
        ))
    });
    let examples = match &from_disk {
        Some((format, reference)) => Docs { format, reference }.examples(),
        None => DOCS.examples(),
    };
    let only = std::env::var("NOTOLIBRA_LEARN_EXAMPLES").ok().map(|w| w.to_lowercase());
    let folder = vault.join("Learning/Reference");
    let _ = std::fs::create_dir_all(&folder);
    let dir = pictures_dir();
    let mut reports = String::new();
    // By where the example is read: (drawn, figures, what went wrong).
    let mut groups: Vec<(&str, usize, usize, Vec<String>)> = Vec::new();
    let started = std::time::Instant::now();
    for example in &examples {
        let name = format!("{} ({})", example.slug(), example.title);
        if only.as_ref().is_some_and(|w| !name.to_lowercase().contains(w)) {
            continue;
        }
        let (page, notes) = learn::explainer::visual::page_with_notes(&example.html, &example.title);
        let file = folder.join(format!("{}.html", example.slug()));
        let _ = std::fs::write(&file, &page);
        // With pictures, the film strips too: what moves, and 3D from other angles.
        let frames: &[f32] = if dir.is_some() { &[0., 0.5, 1.] } else { &[] };
        // (With every figure's other states: an example is clean in each of them.)
        let preview =
            agent::preview_visual(&file.to_string_lossy(), 676., crate::learn::visual_tools::TEXT_SIZE, frames, &[], true, cx).await;
        let group = match groups.iter().position(|g| g.0 == example.topic) {
            Some(at) => at,
            None => {
                groups.push((example.topic, 0, 0, Vec::new()));
                groups.len() - 1
            }
        };
        groups[group].1 += 1;
        match preview {
            Ok(preview) => {
                groups[group].2 += preview.figures.len();
                let wrong: Vec<String> = preview
                    .figures
                    .iter()
                    .flat_map(|f| {
                        f.lines()
                            .filter(|l| {
                                l.contains("stopped with an error")
                                    || l.contains("it stops with an error")
                                    || l.contains("its program failed")
                                    || l.trim_start().starts_with("- layout")
                                    || l.contains("outline covered:")
                            })
                            .map(|l| l.trim().to_owned())
                            .collect::<Vec<_>>()
                    })
                    .chain(preview.problems.iter().map(|p| format!("problem: {p}")))
                    .chain(notes.iter().map(|n| format!("not drawn: {n}")))
                    .collect();
                reports.push_str(&format!(
                    "== {name}: {:.0} pt high\n{}\n{}\n\n",
                    preview.height,
                    preview.figures.join("\n"),
                    preview.problems.join("\n")
                ));
                if !wrong.is_empty() {
                    groups[group].3.push(format!("{name}: {}", wrong.join(" | ")));
                }
                if preview.height < 40. {
                    groups[group].3.push(format!("{name}: drawn {:.0} pt high", preview.height));
                }
                if let Some(dir) = &dir {
                    let _ = std::fs::write(dir.join(format!("reference-{}.png", example.slug())), &preview.png);
                    for (k, (what, png)) in preview.strips.iter().enumerate() {
                        let _ = std::fs::write(dir.join(format!("reference-{}-strip{}.png", example.slug(), k + 1)), png);
                        reports.push_str(&format!("   strip {}: {what}\n", k + 1));
                    }
                }
            }
            Err(error) => groups[group].3.push(format!("{name}: {error}")),
        }
    }
    if let Some(dir) = &dir {
        let _ = std::fs::write(dir.join("reference-reports.txt"), &reports);
    }
    let drawn: usize = groups.iter().map(|g| g.1).sum();
    log::info!("learn: reference: {drawn} examples previewed in {:.1} s", started.elapsed().as_secs_f32());
    for (topic, count, figures, wrong) in &groups {
        let what = if *topic == "core" { "the core's".to_owned() } else { format!("the topic `{topic}`'s") };
        d.ok(
            &format!("reference: {what} examples draw as chat visuals: every figure mounted, nothing outside the format, no layout advice"),
            wrong.is_empty() && *figures >= 1,
            format!(
                "{count} examples, {figures} figure programs; {}",
                if wrong.is_empty() { "all clean".to_owned() } else { wrong.join(" ;; ") }
            ),
        );
    }
    if only.is_none() {
        let count = |topic: &str| groups.iter().find(|g| g.0 == topic).map_or(0, |g| g.1);
        d.ok(
            "reference: the core has six examples, the cookbook fifteen to twenty-two, and motion, layout, charts, kits and 3D their own",
            count("core") == 6
                && (15..=22).contains(&count("examples"))
                && ["page", "motion", "layout", "charts", "kits", "3d"].iter().all(|t| count(t) >= 1),
            format!("{:?}", groups.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>()),
        );
    }
}

/// While a visual or the library is being worked on: every `.html` of the folder
/// `NOTOLIBRA_LEARN_PREVIEW` through the real `html_preview`, as a chat's agent
/// calls it, with its report (`<name>.preview.txt`) and pictures
/// (`<name>.preview-0.png` the visual, `-1.png` on its film strips) written
/// beside it. A file `<name>.args.json` beside a page is merged into its call
/// (`{ "frames": [0, 0.5, 1] }`, `{ "set": { "c1": 1 } }`).
/// `NOTOLIBRA_LEARN_ONLY=preview` runs it alone.
pub async fn preview_folder(d: &mut Driver, vault: &Path, cx: &mut AsyncApp) {
    let Some(folder) = std::env::var_os("NOTOLIBRA_LEARN_PREVIEW").map(PathBuf::from) else {
        d.ok("preview: NOTOLIBRA_LEARN_PREVIEW names a folder of .html visuals", false, "");
        return;
    };
    let mut pages: Vec<PathBuf> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .collect();
    pages.sort();
    for page in pages {
        let name = page.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Ok(html) = std::fs::read_to_string(&page) else { continue };
        let mut args = json!({ "html": html, "title": name });
        if let Some(serde_json::Value::Object(more)) =
            std::fs::read_to_string(folder.join(format!("{name}.args.json"))).ok().and_then(|text| serde_json::from_str(&text).ok())
        {
            for (key, value) in more {
                args[key] = value;
            }
        }
        let started = std::time::Instant::now();
        let result = tool_call(vault, "html_preview", args, cx).await;
        let took = started.elapsed().as_secs_f32();
        let _ = std::fs::write(
            folder.join(format!("{name}.preview.txt")),
            format!(
                "{}\n\n(html_preview took {took:.2} s; {} picture{})\n",
                result.text,
                result.images.len(),
                if result.images.len() == 1 { "" } else { "s" }
            ),
        );
        for (k, picture) in images_of(&result).iter().enumerate() {
            let _ = picture.save(folder.join(format!("{name}.preview-{k}.png")));
        }
        d.ok(&format!("preview: {name} was previewed"), result.success, format!("{took:.2} s, {} pictures", result.images.len()));
    }
}

/// A chart of 4 × 2,000 points in a figure that draws again, for timing a pointer's move over it.
const HEAVY: &str = r#"<!doctype html>
<meta charset="utf-8">
<title>A heavy chart</title>
<script src="explainer.js"></script>

<header><p class="kicker">Check</p><h1>A heavy chart</h1><p class="byline">Four series of 2,000 points in a figure that draws again.</p></header>

<figure id="fig-heavy">
<script>
figure({ width: 760, height: 360 }, f => {
  const shift = f.slider('shift', { min: 0, max: 3, step: 0.5, value: 1 });
  const x = Array.from({ length: 2000 }, (_, i) => i / 100);
  const series = [0, 1, 2, 3].map(k => x.map(v => Math.sin(v * (k + 1) * 0.7) + k * 0.6 + 0.2 * Math.sin(v * 13 + k)));
  return () => {
    f.plot(series.map((y, k) => ({ x, y: k === 0 ? y.map(v => v + shift.value) : y, name: 'series ' + (k + 1), mode: 'lines' })), { xaxis: { title: 'time' }, yaxis: { title: 'value' } });
    f.readout(`shift ${f.num(shift.value)}`);
  };
});
</script>
<figcaption>Four series of 2,000 points.</figcaption>
</figure>
"#;

/// The charts gallery (`fixtures/charts-gallery.html`: every trace type,
/// layout feature and Chart.js option) in the app: mounted, quiet, its
/// tooltips shown, and a pointer's move over a heavy chart timed.
/// `NOTOLIBRA_LEARN_ONLY=charts` runs it alone.
pub async fn gallery(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Charts gallery.html"), learn::explainer::CHARTS_GALLERY);
    let _ = std::fs::write(content.join("A heavy chart.html"), HEAVY);
    let _ = learn::explainer::install_runtime(&content);
    d.frames(700, cx).await;
    let path = format!("{folder}/Charts gallery.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(15_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(600, cx).await;
    let report = look(view, cx, |p, _| p.explainer_for_test());
    d.ok(
        "charts: the gallery draws in the format (no problems), every one of its 74 figures mounted",
        loaded
            && report.as_ref().is_some_and(|r| r.programs == 74 && r.mounted == r.programs && r.failed.is_empty() && r.problems.is_empty()),
        format!("{report:?}"),
    );
    log::info!(
        "learn: charts: the gallery's {} figures ran and mounted in {:.1} ms",
        report.as_ref().map_or(0, |r| r.programs),
        report.as_ref().map_or(0., |r| r.millis)
    );
    let frames = look(view, cx, |p, _| p.explainer_frames_for_test());
    let empty: Vec<usize> =
        frames.iter().enumerate().filter(|(_, f)| f.as_ref().is_none_or(|f| f.shapes.len() < 3)).map(|(i, _)| i).collect();
    d.ok("charts: every figure has a drawing", empty.is_empty() && frames.len() == 74, format!("empty: {empty:?}"));
    // The layout advice, with the app's own text metrics: nothing past an edge, over other text or out of its box.
    // (In the agents' view, wide enough that no figure is scaled down; the check's own pane is narrower.)
    let lints = agent::lints_for_test(vault, &path, 1400., cx).await.unwrap_or_default();
    let spoken: Vec<String> = lints.iter().flat_map(|(name, lines)| lines.iter().map(move |l| format!("{name}: {l}"))).collect();
    d.ok(
        "charts: the layout advice is quiet on all 74 (text measured as the app paints it)",
        lints.len() == 74 && spoken.is_empty(),
        format!("{} lines: {}", spoken.len(), spoken.iter().take(12).cloned().collect::<Vec<_>>().join(" ;; ")),
    );
    if let Some(dir) = pictures_dir() {
        let _ = std::fs::write(dir.join("charts-lints.txt"), spoken.join("\n"));
    }

    // ----- hover: the tooltip a chart draws, in a figure that draws once and in one that draws again
    let modifiers = Modifiers::default();
    for (id, kind) in [("fig-lines", "draws once"), ("fig-hover-redraw", "draws again")] {
        let Some((place, index)) = place_of(view, id, cx) else {
            d.ok(&format!("charts: #{id} is on the page"), false, "");
            continue;
        };
        if let Some(card) = card_of(view, index, cx) {
            reveal(d, view, card.origin.y, cx).await;
        }
        d.frames(200, cx).await;
        let before = frame_at(view, place, cx);
        let texts = |frame: &Option<crate::learn::explainer::engine::Frame>| {
            frame.as_ref().map_or(0, |f| flat(&f.shapes).iter().filter(|s| s["k"] == json!("text")).count())
        };
        let zone = before.as_ref().and_then(|f| {
            flat(&f.shapes).into_iter().find(|s| s.get("hover").is_some_and(|h| !h.is_null())).map(|s| {
                (
                    s["x"].as_f64().unwrap_or(0.) as f32,
                    s["y"].as_f64().unwrap_or(0.) as f32,
                    s["w"].as_f64().unwrap_or(0.) as f32,
                    s["h"].as_f64().unwrap_or(0.) as f32,
                )
            })
        });
        let at = zone.and_then(|(x, y, w, h)| drawing_point(view, place, x + w * 0.42, y + h * 0.5, cx));
        if let Some(at) = at {
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
            d.frames(120, cx).await;
        }
        let over = frame_at(view, place, cx);
        d.shot(&format!("explainer-charts-tooltip-{}", if kind == "draws once" { "static" } else { "redraw" }), None, cx).await;
        if let Some(at) = at {
            mouse(
                d,
                PlatformInput::MouseMove(MouseMoveEvent { position: point(at.x, at.y - px(400.)), pressed_button: None, modifiers }),
                cx,
            );
            d.frames(120, cx).await;
        }
        let left = frame_at(view, place, cx);
        d.ok(
            &format!("charts: a pointer over a chart in a figure that {kind} shows its tooltip, and leaving takes it away"),
            at.is_some()
                && texts(&over) > texts(&before)
                && texts(&left) == texts(&before)
                && over.as_ref().is_some_and(|f| f.error.is_none() && f.problems.is_empty()),
            format!("texts {} → {} → {}; zone {zone:?}", texts(&before), texts(&over), texts(&left)),
        );
    }
    pictures(vault, &path, "charts", &[], cx).await;

    // ----- a pointer's move over a chart of 4 × 2,000 points, in a figure that draws again
    let heavy = format!("{folder}/A heavy chart.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&heavy, cx));
    let loaded = d
        .until(15_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == heavy && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(500, cx).await;
    let mounted = look(view, cx, |p, _| p.explainer_for_test()).map_or(0., |r| r.millis);
    let zone = frame_at(view, 0, cx).and_then(|f| {
        flat(&f.shapes).into_iter().find(|s| s.get("hover").is_some_and(|h| !h.is_null())).map(|s| {
            (
                s["x"].as_f64().unwrap_or(0.) as f32,
                s["y"].as_f64().unwrap_or(0.) as f32,
                s["w"].as_f64().unwrap_or(0.) as f32,
                s["h"].as_f64().unwrap_or(0.) as f32,
            )
        })
    });
    let mut costs = Vec::new();
    let mut shown = 0;
    if let Some((x, y, w, h)) = zone {
        for i in 0..40 {
            let Some(at) = drawing_point(view, 0, x + w * (0.2 + 0.015 * i as f32), y + h * (0.3 + 0.01 * i as f32), cx) else { break };
            let started = std::time::Instant::now();
            mouse(d, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
            costs.push(started.elapsed().as_secs_f32() * 1000.);
            shown +=
                usize::from(frame_at(view, 0, cx).is_some_and(|f| flat(&f.shapes).iter().filter(|s| s["k"] == json!("text")).count() > 0));
            d.wait(4, cx).await;
        }
    }
    costs.sort_by(f32::total_cmp);
    let (median, worst) = (costs.get(costs.len() / 2).copied().unwrap_or(f32::MAX), costs.last().copied().unwrap_or(f32::MAX));
    log::info!(
        "learn: charts: a pointer's move over a chart of 4 × 2,000 points that draws again (handled, drawn and painted): median {median:.1} ms, worst {worst:.1} ms of {}; the figure ran and mounted in {mounted:.1} ms",
        costs.len()
    );
    d.shot("explainer-charts-heavy", None, cx).await;
    d.ok(
        "charts: a pointer's move over a chart of 4 × 2,000 points in a figure that draws again costs 8 ms or less (median)",
        loaded && costs.len() == 40 && shown == 40 && median <= 8.,
        format!("median {median:.1} ms, worst {worst:.1} ms of {}", costs.len()),
    );
}

/// Figures made to be wrong, one fault each, and what the advice must say of each.
const FAULTS: &[(&str, &str, &str)] = &[
    (
        "edge",
        "past the drawing's right edge",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80); f.text(560, 64, 'a label that runs off the edge'); });",
    ),
    (
        "over",
        "overlaps",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80); f.text(60, 60, 'the first of two labels'); f.text(120, 66, 'and the second, on top of it'); });",
    ),
    (
        "box",
        "wider than",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 10, 600, 100, { fill: 'none' }); f.rect(260, 30, 80, 50); f.text(300, 60, 'much too long for it', { 'text-anchor': 'middle' }); });",
    ),
    (
        "outside",
        "wholly outside the drawing",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80); f.circle(720, 60, 20, { fill: 'blue' }); });",
    ),
    (
        "small",
        "under 10 pt",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80); f.text(60, 64, 'tiny words', { 'font-size': 7 }); });",
    ),
    (
        "scaled",
        "shown at",
        "figure({ width: 1280, height: 200 }, f => { f.rect(20, 20, 1240, 160); f.text(60, 100, 'words that are fine at full size', { 'font-size': 13 }); });",
    ),
    (
        "text-contrast",
        "under 3:1 text is hard to read",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80, { fill: 'blue', stroke: 'none' }); f.text(60, 64, 'blue on blue', { fill: 'blue-300' }); });",
    ),
    (
        "shape-contrast",
        "can't be made out",
        "figure({ width: 640, height: 120 }, f => { f.rect(20, 20, 600, 80, { fill: 'green', stroke: 'none' }); f.circle(320, 60, 24, { fill: 'green', stroke: 'none' }); });",
    ),
    (
        "empty",
        "mostly empty",
        "figure({ width: 640, height: 400 }, f => { f.rect(40, 40, 120, 60, { fill: 'blue-soft', stroke: 'blue' }); });",
    ),
    ("tall", "taller than", "figure({ width: 640, height: 900 }, f => { f.rect(20, 20, 600, 860); });"),
    (
        "blob",
        "rounded boxes touch a neighbour",
        "figure({ width: 640, height: 160 }, f => { for (let r = 0; r < 2; r++) for (let c = 0; c < 4; c++) f.rect(200 + c * 60, 20 + r * 60, 60, 60, { fill: 'blue-soft', stroke: 'blue' }); f.rect(20, 20, 150, 120, { fill: 'none' }); f.rect(470, 20, 150, 120, { fill: 'none' }); });",
    ),
    (
        "grid",
        "placed by hand in a grid",
        "figure({ width: 640, height: 160 }, f => { for (let r = 0; r < 2; r++) for (let c = 0; c < 7; c++) { f.rect(40 + c * 82, 16 + r * 68, 70, 56, { rx: 4 }); f.text(75 + c * 82, 50 + r * 68, String(r * 7 + c), { 'text-anchor': 'middle' }); } });",
    ),
    (
        "scene",
        "is mostly empty: its 1 object sits in",
        "figure({ width: 640, height: 300 }, f => { const { THREE, scene, camera } = f.three({ position: [0, 3, 14] }); scene.add(new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'blue' }))); f.render(scene, camera); f.rect(4, 4, 632, 292, { fill: 'none' }); });",
    ),
];

/// A visual with nothing wrong, and three figures a still can't show: a timeline with a track, a stepper, a 3D scene.
const MOVING: &str = r#"<figure id="fig-timeline"><script>
figure({ width: 640, height: 160 }, f => {
  const dot = { x: 60 };
  const tl = f.timeline({ paused: true });
  tl.to(dot, { x: 580, duration: 2, ease: 'none' });
  f.play('▶ Play', { timeline: tl, scrub: true });
  return () => { f.line(60, 80, 580, 80, { stroke: 'line' }); f.circle(dot.x, 80, 14, { fill: 'orange', stroke: 'none' }); };
});
</script></figure>
<figure id="fig-plain-play"><script>
figure({ width: 640, height: 160 }, f => {
  const run = f.play('▶ Run', { duration: 2 });
  return () => { f.line(60, 80, 580, 80, { stroke: 'line' }); f.circle(60 + 260 * run.value, 80, 14, { fill: 'green', stroke: 'none' }); };
});
</script></figure>
<figure id="fig-steps"><script>
figure({ width: 640, height: 160, transition: 0.3 }, f => {
  const step = f.stepper(4);
  return () => { f.line(60, 110, 580, 110, { stroke: 'line' }); f.rect(60 + step.value * 150, 50, 70, 60, { key: 'box', fill: 'blue-soft', stroke: 'blue' }); };
});
</script></figure>
<figure id="fig-space"><script>
figure({ width: 640, height: 320 }, f => {
  const { THREE, scene, camera } = f.three({ position: [4, 3, 5] });
  const box = new THREE.Mesh(new THREE.BoxGeometry(2, 1, 0.5), new THREE.MeshStandardMaterial({ color: 'blue' }));
  scene.add(box, new THREE.GridHelper(6, 6));
  f.orbit(camera);
  return () => f.render(scene, camera);
});
</script></figure>"#;

/// A figure with a choice, a slider and a toggle, that stops with an error on one of its options: its
/// other states are pictured without being asked for, and what is wrong in one of them is said with it.
const STATES: &str = r#"<figure id="fig-states"><script>
figure({ width: 640, height: 160, controls: 'above' }, f => {
  const kind = f.choice(['bars', 'dots'], { label: 'Show' });
  const count = f.slider('how many', { min: 1, max: 9, step: 1, value: 3 });
  const names = f.toggle('names', false), broken = f.toggle('break it', false);
  return () => {
    if (broken.value) f.fillRect(0, 0, 10, 10);
    for (let i = 0; i < count.value; i++) {
      if (kind.value === 'bars') f.rect(40 + i * 62, 40, 50, 80, { fill: 'blue-soft', stroke: 'blue' });
      else f.circle(65 + i * 62, 80, 22, { fill: 'orange-soft', stroke: 'orange' });
      if (names.value) f.text(65 + i * 62, 150, 'a long name ' + i, { 'text-anchor': 'middle', 'font-size': 12 });
    }
  };
});
</script></figure>"#;

/// A cube with labels and text that belong to its scene: in front of it, behind it, at its middle, on its face,
/// and on a second cube wholly behind the first.
const LABELS: &str = r#"<!doctype html>
<meta charset="utf-8">
<title>Labels in a scene</title>
<script src="explainer.js"></script>

<header><p class="kicker">Check</p><h1>Labels in a scene</h1><p class="byline">Labels and text that belong to a 3D scene.</p></header>

<figure id="fig-labels">
<script>
figure({ width: 640, height: 360 }, f => {
  const { THREE, scene, camera } = f.three({ position: [0, 0, 9] });
  const cube = new THREE.Mesh(new THREE.BoxGeometry(2, 2, 2), new THREE.MeshStandardMaterial({ color: 'blue' }));
  const far = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: 'orange' }));
  far.position.set(0, 0, -4);
  scene.add(cube, far);
  f.faceText(cube, 7);
  f.faceText(far, 9);
  f.orbit(camera);
  return () => {
    f.render(scene, camera);
    f.label3d([-2.6, 1.6, 0], 'beside');
    f.label3d([0.6, 0.7, -3], 'behind');
    f.label3d([-0.6, -0.7, -3], 'hidden', { occlude: 'hide' });
    f.label3d([0.5, -0.6, -3], 'on top', { occlude: false });
    f.label3d(cube.position, 'middle');
  };
});
</script>
<figcaption>A cube, and what is written in and round it.</figcaption>
</figure>
"#;

/// The library's first real use (docs/learn-visuals.md → From the first real
/// use): the tutor's two visuals as it wrote them (`learn::explainer`'s
/// `CASE_TENSOR_*_FAULTY`) are told what was wrong with them; the two the
/// reference now teaches (the cookbook's tensor and its block of cubes) are
/// clean in every state; a figure's other states are pictured unasked and
/// `set` pictures one; labels that belong to a scene are hidden by its
/// geometry; and habits from SVG, the canvas and Three.js are answered with
/// the format's way. `NOTOLIBRA_LEARN_ONLY=case` runs it alone.
pub async fn first_use(d: &mut Driver, view: &Entity<LearnPane>, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    let dir = pictures_dir();
    let save = |name: &str, result: &crate::app_tools::ToolResult| {
        if let Some(dir) = &dir {
            let _ = std::fs::write(dir.join(format!("case-{name}.txt")), &result.text);
            for (k, picture) in images_of(result).iter().enumerate() {
                let _ = picture.save(dir.join(format!("case-{name}-{k}.png")));
            }
        }
    };
    // ----- what the tutor made, as it made it
    let flat_one = tool_call(
        vault,
        "html_preview",
        json!({ "html": learn::explainer::CASE_TENSOR_2D_FAULTY, "title": "Which dims a sum pools together" }),
        cx,
    )
    .await;
    save("2d-faulty", &flat_one);
    let said = advice(&flat_one.text);
    d.ok(
        "case: the tutor's 24 rounded boxes placed edge to edge are told they read as a blob, with the kits that draw the grid",
        flat_one.success
            && said.len() == 1
            && said[0].contains("24 rounded boxes touch a neighbour")
            && said[0].contains("rx: 0")
            && said[0].contains("f.tensor, f.matrix, f.cells and f.table")
            && said[0].contains("visual_format topic \"kits\"")
            && flat_one.text.contains("No format problems."),
        format!("{said:?}"),
    );
    d.ok(
        "case: its other two choices are pictured without being asked for",
        flat_one.images.len() == 2 && flat_one.text.contains("Figure 1 with c0 = sum((2, 0)); with c0 = sum(2)"),
        flat_one.text.lines().rev().take(3).collect::<Vec<_>>().join(" / "),
    );
    let started = std::time::Instant::now();
    let block = tool_call(vault, "html_preview", json!({ "html": learn::explainer::CASE_TENSOR_3D_FAULTY, "title": "Summing dims of a 3D tensor, as a block", "frames": [0, 0.5, 1] }), cx).await;
    let took = started.elapsed().as_secs_f32();
    save("3d-faulty", &block);
    let said = advice(&block.text);
    d.ok(
        "case: the tutor's block of cubes is told its collapsed scene is mostly empty, in the state where it is, with f.fit",
        block.success
            && said.iter().any(|l| {
                l.starts_with("- layout (with c1 = ")
                    && l.contains("the 3D scene at (0, 0), 640 × 360 is mostly empty")
                    && l.contains("f.fit(camera, scene)")
                    && l.contains("f.three({ fit: true })")
            }),
        format!("{said:?}"),
    );
    d.ok(
        "case: the slider's middle and end and each choice are pictured, then the scene from two more angles, in three pictures",
        block.images.len() == 3
            && block.text.contains(
                "Figure 1 with c0 = sum((2, 0)); with c0 = sum(2); with c1 = 0.5; with c1 = 1 (left to right, then the next row)",
            )
            && block.text.contains("its 3D scene as shown, turned 72° to the right"),
        format!("{took:.2} s; {}", block.text.lines().rev().take(3).collect::<Vec<_>>().join(" / ")),
    );
    // One named state, without editing the page: by the control's label.
    let end = tool_call(
        vault,
        "html_preview",
        json!({ "html": learn::explainer::CASE_TENSOR_3D_FAULTY, "set": { "c0": "sum((1, 2))", "collapse the summed dims": 1 } }),
        cx,
    )
    .await;
    save("3d-faulty-set", &end);
    d.ok(
        "html_preview: `set` pictures one named state (a slider by its label, a choice by an option's label), and says which",
        end.success
            && end.images.len() == 1
            && end.text.contains("Pictured as set: Figure 1 with c0 = sum((1, 2)), c1 = 1.")
            && end.text.contains("slider `c1` “collapse the summed dims” at 1")
            && end.text.contains("[sum((1, 2))]")
            && advice(&end.text).iter().any(|l| l.starts_with("- layout: the 3D scene") && l.contains("mostly empty")),
        end.text.lines().take(8).collect::<Vec<_>>().join(" / "),
    );
    let unknown =
        tool_call(vault, "html_preview", json!({ "html": learn::explainer::CASE_TENSOR_3D_FAULTY, "set": { "squash": 1 } }), cx).await;
    d.ok(
        "html_preview: `set` with a control no figure has says which controls there are",
        !unknown.success && unknown.text.contains("no figure has") && unknown.text.contains("slider `c1` “collapse the summed dims”"),
        &unknown.text,
    );

    // ----- what the reference teaches now: the same two requests, clean in every state
    let examples = learn::explainer::reference::examples();
    // (The tensor's example is in the topic `kits` and again in the cookbook: one example, by its first place.)
    for (name, words, pictures) in [("2d", "f.tensor(T, {", 3), ("3d", "f.faceText(c.mesh,", 4)] {
        let Some(example) = examples.iter().find(|e| e.html.contains(words)) else {
            d.ok(&format!("case: the reference has an example with {words}"), false, "");
            continue;
        };
        let started = std::time::Instant::now();
        let result =
            tool_call(vault, "html_preview", json!({ "html": example.html, "title": example.title, "frames": [0, 0.5, 1] }), cx).await;
        let took = started.elapsed().as_secs_f32();
        save(name, &result);
        d.ok(
            &format!("case: the visual the reference teaches for it (“{}”) is clean on its first preview, in every state of its choice and at every moment of its timeline", example.title),
            result.success && advice(&result.text).is_empty() && result.text.contains("No problems found. The picture is the test") && result.images.len() == pictures && result.text.contains("with c0 = sum((2, 0)); with c0 = sum(2)") && result.text.contains("at 0%, 50%, 100%"),
            format!("{took:.2} s, {} pictures; {:?}", result.images.len(), advice(&result.text)),
        );
        log::info!("learn: case: html_preview of “{}” with frames took {took:.2} s", example.title);
    }

    // ----- a figure's other states, and what is wrong in one of them
    let started = std::time::Instant::now();
    let states = tool_call(vault, "html_preview", json!({ "html": STATES, "title": "States" }), cx).await;
    let took = started.elapsed().as_secs_f32();
    save("states", &states);
    d.ok(
        "html_preview: a figure's other states are pictured unasked (each other option of a choice, a slider's ends and middle, a toggle the other way), in under 2 s",
        states.success && states.images.len() == 2 && states.text.contains("#fig-states (unnumbered) with c0 = dots; with c1 = 1; with c1 = 5; with c1 = 9; with c2 on; with c3 on (left to right, then the next row)") && took < 2.,
        format!("{took:.2} s; {}", states.text.lines().rev().take(2).collect::<Vec<_>>().join(" / ")),
    );
    d.ok(
        "html_preview: a figure that stops in another state is named with the state and the error (a canvas habit, told the format's way), and advice of another state says which",
        states.text.contains("- with c3 on, it stops with an error: f.fillRect isn't in the format: there is no canvas context: f's own calls draw: f.rect(x, y, w, h, { fill, stroke, rx })") && states.text.contains("A figure stops with an error in one of its other states") && advice(&states.text).iter().any(|l| l.starts_with("- layout (with c2 on): ") && l.contains("overlaps")),
        states.text.lines().filter(|l| l.contains("with c")).collect::<Vec<_>>().join(" / "),
    );
    let quiet = tool_call(vault, "html_preview", json!({ "html": STATES, "states": false }), cx).await;
    d.ok(
        "html_preview: `states: false` pictures the first state alone",
        quiet.success && quiet.images.len() == 1 && !quiet.text.contains("Film strips"),
        quiet.text.lines().rev().take(2).collect::<Vec<_>>().join(" / "),
    );

    // ----- habits from other libraries: taken where they are unambiguous, else told the format's way
    let habits = r#"<figure id="fig-habits"><script>
figure({ width: 640, height: 120 }, f => {
  f.rect(20, 20, 200, 80, { fillStyle: 'blue', lineWidth: 3, strokeStyle: 'ink' });
  f.text(120, 66, 'canvas names', { textAlign: 'center', font: 'bold 15px sans-serif', color: 'bg', dy: 2 });
  f.text(430, 64, 'turned', { transform: 'rotate(-90)' });
});
</script></figure>
<figure id="fig-global"><script>
figure({ width: 640, height: 120 }, f => { const scene = new THREE.Scene(); });
</script></figure>"#;
    let told = tool_call(vault, "html_preview", json!({ "html": habits, "title": "Habits" }), cx).await;
    save("habits", &told);
    d.ok(
        "html_preview: a `transform` on a shape is told to be a group's, and a global THREE where it comes from; the canvas's and CSS's own spellings are taken without a word",
        told.success
            && told.text.contains("\"transform\" isn't a style key here: wrap the shape in f.group({ rotate: deg | [deg, cx, cy], translate: [x, y], scale }, () => { … }) (visual_format topic \"shapes\")")
            && told.text.contains("THREE isn't defined in a figure: THREE comes from the figure: const { THREE, scene, camera } = f.three() (visual_format topic \"3d\")")
            && !told.text.contains("fillStyle")
            && !told.text.contains("\"font\"")
            && !told.text.contains("\"dy\""),
        &told.text,
    );

    // ----- labels and text that belong to a 3D scene: hidden by its geometry, as the picture's own depth buffer says
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let _ = std::fs::write(content.join("Labels in a scene.html"), LABELS);
    let _ = learn::explainer::install_runtime(&content);
    d.frames(400, cx).await;
    let path = format!("{folder}/Labels in a scene.html");
    with(d, view, cx, |p, _, cx| p.open_native_explainer(&path, cx));
    let loaded = d
        .until(15_000, cx, |cx| look(view, cx, |p, _| p.explainer_for_test().is_some_and(|r| r.path == path && r.drawn.1 > 0)))
        .await
        .is_some();
    d.frames(500, cx).await;
    let labels = look(view, cx, |p, _| p.explainer_labels_for_test(0));
    let opacity = |words: &str| labels.iter().find(|(w, _)| w == words).map(|(_, o)| *o);
    d.ok(
        "3d labels: a label beside the scene's geometry is whole, one behind it fades to a quarter (or hides, asked to), one at a mesh's middle is seen through its own mesh, and text on a hidden mesh's face is hidden",
        loaded && opacity("beside") == Some(1.) && opacity("behind") == Some(0.25) && opacity("hidden") == Some(0.) && opacity("middle") == Some(1.) && opacity("7") == Some(1.) && opacity("9") == Some(0.) && opacity("on top").is_none(),
        format!("{labels:?}"),
    );
    let frame = frame_at(view, 0, cx);
    let plates =
        frame.as_ref().map_or(0, |f| flat(&f.shapes).iter().filter(|s| s["k"] == json!("rect") && s["by"] == json!("label3d")).count());
    d.ok(
        "3d labels: each of f.label3d's labels has its backing, marked as the label's own",
        plates == 5 && frame.as_ref().is_some_and(|f| f.problems.is_empty() && f.error.is_none()),
        format!("{plates} backings"),
    );
    d.shot("explainer-3d-labels", None, cx).await;
    // Turned half way round: the far cube is now in front, its text seen and the near one's hidden.
    if let (Some(at), Some(to)) = (drawing_point(view, 0, 320., 180., cx), drawing_point(view, 0, 500., 180., cx)) {
        let modifiers = Modifiers::default();
        mouse(
            d,
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        for i in 1..=6 {
            let x = at.x + (to.x - at.x) * (i as f32 / 6.);
            mouse(
                d,
                PlatformInput::MouseMove(MouseMoveEvent { position: point(x, at.y), pressed_button: Some(MouseButton::Left), modifiers }),
                cx,
            );
            d.frames(30, cx).await;
        }
        mouse(d, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers, click_count: 1 }), cx);
    }
    d.frames(400, cx).await;
    let turned = look(view, cx, |p, _| p.explainer_labels_for_test(0));
    let seen = |words: &str| turned.iter().filter(|(w, _)| w == words).map(|(_, o)| *o).fold(0f32, f32::max);
    d.ok(
        "3d labels: turned half way round by a real drag, the far cube's text is seen and the near one's is hidden behind it",
        seen("9") == 1. && seen("7") == 0.,
        format!("{turned:?}"),
    );
    d.shot("explainer-3d-labels-turned", None, cx).await;
}

/// How unlike two pictures are: the share of sampled pixels that differ.
fn unlike(a: &image::RgbaImage, b: &image::RgbaImage) -> f32 {
    if a.dimensions() != b.dimensions() || a.width() == 0 {
        return 1.;
    }
    let (mut differ, mut all) = (0, 0);
    for y in (0..a.height()).step_by(3) {
        for x in (0..a.width()).step_by(3) {
            let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
            all += 1;
            differ += usize::from(p.iter().zip(q).take(3).any(|(m, n)| (*m as i32 - n as i32).abs() > 24));
        }
    }
    differ as f32 / all.max(1) as f32
}

/// The layout advice (`explainer::lint`): quiet on the five fixture pages
/// (the format's samplers and the charts gallery, as Learn draws them),
/// speaking on figures made to be wrong, each of its own fault; and
/// `html_preview`'s film strips. `NOTOLIBRA_LEARN_ONLY=lints` runs it alone.
pub async fn lints(d: &mut Driver, vault: &Path, folder: &str, cx: &mut AsyncApp) {
    let content = vault.join(folder);
    let _ = std::fs::create_dir_all(&content);
    let pages = [
        ("Version 4.html", learn::explainer::V4_SAMPLER),
        ("Version 4 in 3D.html", learn::explainer::V4_3D_SAMPLER),
        ("Version 4 in motion.html", learn::explainer::V4_MOTION_SAMPLER),
        ("Version 4's kits.html", learn::explainer::V4_KITS_SAMPLER),
        ("Charts gallery.html", learn::explainer::CHARTS_GALLERY),
    ];
    for (name, page) in pages {
        let _ = std::fs::write(content.join(name), page);
    }
    let _ = learn::explainer::install_runtime(&content);
    d.frames(700, cx).await;
    let dir = pictures_dir();
    // ----- quiet where nothing is wrong
    // (As `view_explainer` and `explainer_figure` would report them, in a pane wide enough for the widest figure.)
    let mut said = Vec::new();
    let mut figures = 0;
    for (name, _) in pages {
        match agent::lints_for_test(vault, &format!("{folder}/{name}"), 1400., cx).await {
            Ok(lints) => {
                figures += lints.len();
                said.extend(lints.iter().flat_map(|(figure, lines)| lines.iter().map(move |l| format!("{name} {figure}: {l}"))));
            }
            Err(error) => said.push(format!("{name}: {error}")),
        }
    }
    if let Some(dir) = &dir {
        let _ = std::fs::write(dir.join("fixtures-lints.txt"), said.join("\n"));
    }
    d.ok(
        "lints: the layout advice is quiet on the five fixture pages (the four samplers and the charts gallery, as Learn draws them)",
        said.is_empty() && figures > 110,
        format!("{figures} figures, {} lines: {}", said.len(), said.iter().take(10).cloned().collect::<Vec<_>>().join(" ;; ")),
    );
    // And `view_explainer` says nothing of layout where there is nothing to say.
    let quiet =
        tool_call(vault, "view_explainer", json!({ "file": format!("{folder}/Version 4's kits.html"), "width": 1400, "fresh": true }), cx)
            .await;
    d.ok(
        "lints: view_explainer's report of a page with nothing wrong has no layout advice",
        quiet.success && !quiet.text.contains("Layout advice") && said.iter().all(|l| !l.contains("kits.html")),
        quiet.text.lines().rev().take(2).collect::<Vec<_>>().join(" / "),
    );
    // (The chat-less view keeps the width it was last given: back to its own for the checks that follow.)
    let _ =
        tool_call(vault, "view_explainer", json!({ "file": format!("{folder}/Version 4's kits.html"), "width": agent::WIDTH }), cx).await;

    // ----- speaking where something is: one fault a figure, each named for what it is
    let html: String =
        FAULTS.iter().map(|(id, _, script)| format!("<figure id=\"fault-{id}\"><script>{script}</script></figure>\n")).collect();
    let result = tool_call(vault, "html_preview", json!({ "html": html, "title": "Faults" }), cx).await;
    if let (Some(dir), Some(picture)) = (&dir, images_of(&result).first()) {
        let _ = picture.save(dir.join("lints-faults.png"));
        let _ = std::fs::write(dir.join("lints-faults.txt"), &result.text);
    }
    // Each figure's part of the report: from its name to the next figure's.
    let block = |id: &str| -> String {
        let name = format!("#fault-{id} ");
        let Some(start) = result.text.find(&name) else { return String::new() };
        let rest = &result.text[start..];
        let end = rest[1..].find("#fault-").map_or(rest.len(), |at| at + 1);
        rest[..end].to_owned()
    };
    for (id, phrase, _) in FAULTS {
        let own = advice(&block(id));
        d.ok(
            &format!("lints: a figure made wrong ({id}) is told so: “{phrase}”, naming the shape and the fix"),
            result.success && own.iter().any(|l| l.contains(phrase)) && own.len() <= 2,
            format!("{own:?}"),
        );
    }
    d.ok(
        "lints: advice doesn't stop a visual (html_preview says how many pieces, and that there are no format problems)",
        result.success
            && result.text.contains("pieces of layout advice above")
            && result.text.contains("No format problems.")
            && result.images.len() == 1,
        result.text.lines().rev().take(3).collect::<Vec<_>>().join(" / "),
    );

    // ----- film strips, and a clean visual
    let still = tool_call(vault, "html_preview", json!({ "html": MOVING, "title": "Moving" }), cx).await;
    d.ok(
        "html_preview: a visual with nothing wrong is said to be ready, with what the learner can do with each figure, and one picture",
        still.success
            && still.text.contains("No problems found. The picture is the test")
            && advice(&still.text).is_empty()
            && still.images.len() == 1
            && still.text.contains("the learner can: play it with “▶ Play” and drag its track to any moment")
            && still.text.contains("step through its 4 steps with Back and Next")
            && still.text.contains("turn the 3D scene by dragging it"),
        &still.text,
    );
    let started = std::time::Instant::now();
    let film = tool_call(vault, "html_preview", json!({ "html": MOVING, "title": "Moving", "frames": [0, 0.5, 1] }), cx).await;
    let took = started.elapsed().as_secs_f32();
    let strips = images_of(&film);
    if let Some(dir) = &dir {
        for (k, strip) in strips.iter().enumerate() {
            let _ = strip.save(dir.join(format!("lints-film-{k}.png")));
        }
        let _ = std::fs::write(dir.join("lints-film.txt"), &film.text);
    }
    // A strip's tiles, left to right (three to a row, 8 pixels between).
    let tiles = |strip: &image::RgbaImage| -> Vec<image::RgbaImage> {
        let w = (strip.width().saturating_sub(8 * 4)) / 3;
        (0..3).map(|i| image::imageops::crop_imm(strip, 8 + i * (w + 8), 8, w, strip.height().saturating_sub(16)).to_image()).collect()
    };
    let moves = |k: usize| {
        strips
            .get(k)
            .map(|s| tiles(s))
            .is_some_and(|t| unlike(&t[0], &t[1]) > 0.002 && unlike(&t[1], &t[2]) > 0.002 && unlike(&t[0], &t[2]) > 0.002)
    };
    d.ok(
        "html_preview: `frames` adds a film strip a figure: a timeline at each fraction of its length, a plain play run to them, a stepper's steps, a 3D scene from two more angles; each tile differs",
        film.success && strips.len() == 5 && (1..=4).all(moves) && film.text.contains("Film strips") && film.text.contains("at 0%, 50%, 100% of its 2.00 s") && film.text.contains("steps 1 to 4 of 4") && film.text.contains("3D scene as shown, turned 72° to the right"),
        format!("{} pictures in {took:.1} s; {}", strips.len(), film.text.lines().filter(|l| l.contains("Figure") || l.contains("strip") || l.contains("unnumbered") || l.contains("#fig")).collect::<Vec<_>>().join(" / ")),
    );
    let none = tool_call(vault, "html_preview", json!({ "html": "<p>Words alone.</p>", "frames": [0, 1] }), cx).await;
    d.ok(
        "html_preview: `frames` on a visual with nothing that moves says there is no film strip",
        none.success && none.images.len() == 1 && none.text.contains("there is no film strip"),
        &none.text,
    );
}
