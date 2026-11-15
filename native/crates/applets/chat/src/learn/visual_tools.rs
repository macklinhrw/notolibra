//! Visuals in replies (docs/native-chat.md → Visuals in replies), after T3
//! Code's `html_preview` and `html_render` (upstream d897d3f,
//! `apps/server/src/mcp/toolkits/html`): an agent checks a page, then shows
//! it inline above its reply. Here the page is in the explainer format and
//! Learn's view draws it natively (no browser), so a chat visual looks and
//! acts like an explainer's figures.
//!
//! - `visual_format`: the format's reference (`learn::explainer::reference`,
//!   cut from docs/learn-explainer-format.md and docs/learn-visual-reference.md):
//!   a short core, read once before a first visual, and topics read as needed.
//! - `html_preview`: the page drawn as its row will draw it, pictured, with
//!   its height, figures, problems and layout advice (`explainer::lint`);
//!   with `frames`, film strips of what moves and of 3D scenes.
//! - `html_render`: checks the page, keeps it with the chat's images
//!   (`<images>/visuals/<id>.html`, deleted with the chat) and answers with
//!   the marker the timeline reads (`chat_model::visuals`).

use crate::agent_tools::{Args, Call, Category, Effect, Tool, ToolResult, integer, string};
use gpui_kit::*;
use serde_json::json;
use std::path::PathBuf;

/// The reply column's width a visual is drawn at (the chat pane's widest).
pub const WIDTH: f32 = 676.;
/// The prose's size in a chat visual (the explainer's 17 is too large beside a reply's 14).
pub const TEXT_SIZE: f32 = 15.;

fn visual_format(call: Call, _cx: &mut App) -> Task<ToolResult> {
    Task::ready(ToolResult::ok(learn::explainer::reference::answer(call.args.text("topic").as_deref())))
}

/// The page for a call's `html` and `title`, its format problems, and what an inline `<svg>` had that isn't drawn.
fn page_of(call: &Call) -> Result<(String, String, Vec<String>, Vec<String>), String> {
    let html = call.args.required("html")?;
    if html.len() > 512_000 {
        return Err("The page is over 512,000 characters; make it smaller.".into());
    }
    let title = call.args.text("title").unwrap_or_default();
    let (page, notes) = learn::explainer::visual::page_with_notes(&html, &title);
    // A chat visual loads no runtime and no lesson's components; the format's other checks apply.
    let problems: Vec<String> = learn::explainer::check(&page).into_iter().filter(|p| !p.contains("components.js")).collect();
    Ok((page, title, problems, notes))
}

fn problems_text(problems: &[String]) -> String {
    format!(
        "{} problem{} with the explainer format (visual_format has the reference, by topic):\n{}",
        problems.len(),
        if problems.len() == 1 { "" } else { "s" },
        problems.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n")
    )
}

fn visuals_dir(call: &Call, cx: &App) -> Result<PathBuf, String> {
    let chat = call.chat.as_deref().ok_or("html_render shows a visual in a chat; this call has no chat.")?;
    crate::chat::chat_images_dir(&call.vault, chat, cx).map(|d| d.join("visuals")).ok_or_else(|| "This chat isn't loaded.".into())
}

fn html_preview(call: Call, cx: &mut App) -> Task<ToolResult> {
    let (page, _, problems, notes) = match page_of(&call) {
        Ok(page) => page,
        Err(error) => return Task::ready(ToolResult::failed(error)),
    };
    let width = call.args.get("width").and_then(serde_json::Value::as_f64).map_or(WIDTH, |w| (w as f32).clamp(240., 1600.));
    // Fractions of an animation's length, in order: `[0, 0.5, 1]`; `true` is those three.
    let mut frames: Vec<f32> = match call.args.get("frames") {
        Some(serde_json::Value::Array(list)) => {
            list.iter().filter_map(serde_json::Value::as_f64).map(|f| (f as f32).clamp(0., 1.)).collect()
        }
        Some(serde_json::Value::Bool(true)) => vec![0., 0.5, 1.],
        _ => Vec::new(),
    };
    frames.sort_by(f32::total_cmp);
    frames.dedup();
    frames.truncate(6);
    // One named state: `set: { c0: "sum((2, 0))", c1: 1 }`, by a control's id or its label.
    let set: Vec<(String, serde_json::Value)> = match call.args.get("set") {
        Some(serde_json::Value::Object(map)) => map.iter().map(|(name, value)| (name.clone(), value.clone())).collect(),
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(other) => {
            return Task::ready(ToolResult::failed(format!(
                "`set` is an object of controls and their values, by id or label, as {{ \"c0\": \"sum((2, 0))\", \"c1\": 1 }}, not {other}."
            )));
        }
    };
    // (`states: false` leaves out the pictures of the figures' other states.)
    let states = call.args.get("states").and_then(serde_json::Value::as_bool).unwrap_or(true);
    let Some(folder) = crate::vaults::support_dir().map(|d| d.join("visual-previews")) else {
        return Task::ready(ToolResult::failed("The app's support folder is missing."));
    };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let file = folder.join(format!("{}.html", uuid::Uuid::new_v4()));
        if let Err(error) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, &page)) {
            return ToolResult::failed(format!("The preview couldn't be written: {error}"));
        }
        let drawn = crate::learn::explainer::agent::preview_visual(&file.to_string_lossy(), width, TEXT_SIZE, &frames, &set, states, cx).await;
        let _ = std::fs::remove_file(&file);
        let preview = match drawn {
            Ok(preview) => preview,
            Err(error) => return ToolResult::failed(error),
        };
        let mut text = format!("Drawn as the chat will show it: {width:.0} points wide, {:.0} high.", preview.height);
        if !preview.set.is_empty() {
            text.push_str(&format!("\nPictured as set: {}.", preview.set.join("; ")));
        }
        if !preview.figures.is_empty() {
            text.push_str(&format!("\nFigure programs:\n{}", preview.figures.join("\n")));
        }
        // The page's own list holds the format problems and what its scripts raised.
        let mut all = problems;
        for p in preview.problems {
            if !all.contains(&p) && !p.contains("components.js") {
                all.push(p);
            }
        }
        if !notes.is_empty() {
            text.push_str(&format!("\nYour <svg> had what isn't drawn:\n{}", notes.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n")));
        }
        let covered = preview.figures.iter().any(|f| f.contains("outline covered:"));
        if covered {
            text.push_str("\nA figure has an outline that later shapes paint over (\"outline covered\" above); it looks uneven. Draw that shape after the ones it touches before html_render.");
        }
        let advice = preview.figures.iter().map(|f| f.matches("\n- layout").count()).sum::<usize>();
        if advice > 0 {
            text.push_str(&format!("\n{advice} piece{} of layout advice above (\"layout\", with the state it is seen in): what the learner would see wrong, measured as the app draws it. Fix {} before html_render; advice doesn't stop it.", if advice == 1 { "" } else { "s" }, if advice == 1 { "it" } else { "them" }));
        }
        let stops = preview.figures.iter().any(|f| f.contains("it stops with an error"));
        if stops {
            text.push_str("\nA figure stops with an error in one of its other states (above): fix it before html_render.");
        }
        if all.is_empty() {
            text.push_str(if covered || advice > 0 || stops { "\nNo format problems." } else { "\nNo problems found. The picture is the test: look at it, and at each film strip, before html_render." });
        } else {
            text.push_str(&format!("\n{}\nhtml_render refuses a page with format problems; fix them first.", problems_text(&all)));
        }
        if !preview.strips.is_empty() {
            text.push_str(&format!("\nFilm strips, one picture each after the first, in this order:\n{}", preview.strips.iter().enumerate().map(|(i, (what, _))| format!("{}. {what}", i + 1)).collect::<Vec<_>>().join("\n")));
        } else if !frames.is_empty() {
            text.push_str("\nframes: no figure here has a play control, a stepper or a 3D scene that turns, so there is no film strip.");
        }
        for note in &preview.notes {
            text.push_str(&format!("\n{note}"));
        }
        use base64::Engine as _;
        let mut result = ToolResult::ok(text).with_image("image/png", base64::engine::general_purpose::STANDARD.encode(preview.png));
        for (_, png) in preview.strips {
            result = result.with_image("image/png", base64::engine::general_purpose::STANDARD.encode(png));
        }
        result
    })
}

fn html_render(call: Call, cx: &mut App) -> Task<ToolResult> {
    let (page, title, problems, _) = match page_of(&call) {
        Ok(page) => page,
        Err(error) => return Task::ready(ToolResult::failed(error)),
    };
    if title.trim().is_empty() {
        return Task::ready(ToolResult::failed("Give `title`: a short name for the visual (it names it when copied or found)."));
    }
    if !problems.is_empty() {
        return Task::ready(ToolResult::failed(format!("Not shown. {}", problems_text(&problems))));
    }
    let dir = match visuals_dir(&call, cx) {
        Ok(dir) => dir,
        Err(error) => return Task::ready(ToolResult::failed(error)),
    };
    cx.background_spawn(async move {
        let id = uuid::Uuid::new_v4().to_string();
        match std::fs::create_dir_all(&dir).and_then(|_| chat_store::write_file(&dir.join(format!("{id}.html")), page.as_bytes())) {
            // The marker first, so a clipped output still carries it.
            Ok(()) => ToolResult::ok(format!("{}\nShown to the reader above your reply. Don't describe or restate it; reply with what it doesn't already say (pointing at it is fine).", chat_model::visuals::marker(&id))),
            Err(error) => ToolResult::failed(format!("The visual couldn't be kept: {error}")),
        }
    })
}

fn html_arg() -> serde_json::Value {
    string(
        "The visual in the explainer format: its content (paragraphs, tables, <figure> programs, inline <svg>, <pre class=\"mermaid\">), or a whole HTML document. visual_format has the reference.",
    )
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "visual_format",
            category: Category::App,
            effect: Effect::Reads,
            description: "The reference for visuals (html_preview, html_render). Each part of a visual copies an API you know: HTML (a strict subset) and LaTeX math, SVG shapes and inline <svg>, Tailwind's colour names (blue-200, blue/40), Plotly.js (f.plot) and Chart.js (f.chart) charts, GSAP tweens and timelines (f.to, f.timeline), Three.js scenes (f.three) and Plotly's 3D traces, d3, dagre and XState data shapes (f.graph, f.tree, f.stateMachine and other kits), Mermaid (<pre class=\"mermaid\">). With no topic it gives the core: a visual's shape, a figure program, the palette, which picture suits which idea, how to check and show, five examples and the list of topics. Read it once before your first visual in a chat, then only the topics that visual needs.",
            schema: || {
                (
                    json!({ "topic": string("One topic whole, or several (\"charts, 3d\"): page, shapes, colour, interaction, motion, layout, charts, kits, 3d, examples (a cookbook of whole visuals to adapt). Omit it for the core.") }),
                    &[],
                )
            },
            title: |args: &Args, running| match args.text("topic").filter(|t| !t.trim().is_empty()) {
                Some(topic) => format!("{} the visual format: {}", if running { "Reading" } else { "Read" }, topic.trim()),
                None => if running { "Reading the visual format" } else { "Read the visual format" }.into(),
            },
            run: visual_format,
        },
        Tool {
            name: "html_preview",
            category: Category::App,
            effect: Effect::Reads,
            description: "Check a visual before html_render: draws it as the chat will (natively, in the app's theme) and returns a picture, its height, each figure program's controls or error and what the learner can do with it, format problems, and layout advice measured as the app draws it (text past the edge, over other text or overflowing its box, shapes outside the drawing, text under 10 pt, colours too close to what is behind them, a mostly empty drawing or 3D scene, rounded boxes that touch, a grid of boxes placed by hand). Film strips follow the picture: each figure in its other states (every option of a choice, a slider at its ends and middle, a toggle the other way), with the advice for each; with frames, also an animation at those fractions of its length, a stepper at each step, a 3D scene from two more angles. set pictures one state you name instead. The picture is the test: look at every one, fix what you see and what is reported, then html_render.",
            schema: || {
                (
                    json!({
                        "html": html_arg(),
                        "title": string("Optional: the visual's title."),
                        "width": integer("Points wide, 240 to 1600. Default 676, the reply column.", 240),
                        "frames": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 1 }, "maxItems": 6, "description": "For a visual that moves or has depth: fractions of an animation's length to picture, such as [0, 0.5, 1]. Each figure with a play control is pictured at them, each stepper at its first steps, each 3D scene from two more angles, as extra pictures." },
                        "set": { "type": "object", "description": "Picture one state: controls and the values to put them at before the picture, by a control's id or its label, such as { \"c0\": \"sum((2, 0))\", \"c1\": 1 }. A choice takes an option's label or value, a slider a number, a toggle true or false, a text field text, a play button's track a second, a stepper a step from 1. With set, the other states aren't pictured." },
                        "states": { "type": "boolean", "description": "false leaves out the film strips of the figures' other states. Default true." },
                    }),
                    &["html"],
                )
            },
            title: |_: &Args, running| if running { "Previewing a visual" } else { "Previewed a visual" }.into(),
            run: html_preview,
        },
        Tool {
            name: "html_render",
            category: Category::App,
            effect: Effect::Shows,
            description: "Show a finished visual (chart, diagram, interactive figure, table) inline in this chat, above your final reply. Check it with html_preview first. Your reply adds what the visual doesn't already show, without describing it.",
            schema: || (json!({ "html": html_arg(), "title": string("A short name for the visual.") }), &["html", "title"]),
            title: |args: &Args, running| {
                format!("{} {}", if running { "Showing" } else { "Showed" }, args.text("title").unwrap_or_else(|| "a visual".into()))
            },
            run: html_render,
        },
    ]
}
