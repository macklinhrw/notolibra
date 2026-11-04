//! Visuals in replies (docs/native-chat.md → Visuals in replies), after T3
//! Code's `html_preview` and `html_render` (upstream d897d3f,
//! `apps/server/src/mcp/toolkits/html`): an agent checks a page, then shows
//! it inline above its reply. Here the page is in the explainer format and
//! Learn's view draws it natively (no browser), so a chat visual looks and
//! acts like an explainer's figures.
//!
//! - `visual_format`: the format's reference, read once before a first visual.
//! - `html_preview`: the page drawn as its row will draw it, pictured, with
//!   its height, figures and problems.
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

const FORMAT_DOC: &str = include_str!("../../../../../../docs/learn-explainer-format.md");

/// The format's reference for chat visuals: the format doc from its text
/// and layout through its components and charts, up to its checks.
fn reference() -> String {
    let start = FORMAT_DOC.find("## What each part mimics").unwrap_or(0);
    let end = FORMAT_DOC.find("## Checking").unwrap_or(FORMAT_DOC.len());
    let body = &FORMAT_DOC[start..end];
    format!(
        "A visual is content in the explainer format, and each part copies an API you know: HTML (a strict subset) for text and layout, LaTeX for math, SVG for figure shapes and inline <svg>, Plotly.js (f.plot) and Chart.js (f.chart) for charts, Mermaid (<pre class=\"mermaid\">) for diagrams. Give html_preview and html_render the content, or a whole HTML document; the page's head lines are added for you. In a chat visual: no <header>, sections are optional, components.js isn't loaded (define a component in the visual's own page script), and checklists, stopwatches and quiz links keep nothing.\n\n{body}"
    )
}

fn visual_format(_call: Call, _cx: &mut App) -> Task<ToolResult> {
    Task::ready(ToolResult::ok(reference()))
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
    format!("{} problem{} with the explainer format (visual_format has the reference):\n{}", problems.len(), if problems.len() == 1 { "" } else { "s" }, problems.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n"))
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
    let Some(folder) = crate::vaults::support_dir().map(|d| d.join("visual-previews")) else { return Task::ready(ToolResult::failed("The app's support folder is missing.")) };
    cx.spawn(async move |cx: &mut AsyncApp| {
        let file = folder.join(format!("{}.html", uuid::Uuid::new_v4()));
        if let Err(error) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&file, &page)) {
            return ToolResult::failed(format!("The preview couldn't be written: {error}"));
        }
        let drawn = crate::learn::explainer::agent::preview_visual(&file.to_string_lossy(), width, TEXT_SIZE, cx).await;
        let _ = std::fs::remove_file(&file);
        let preview = match drawn {
            Ok(preview) => preview,
            Err(error) => return ToolResult::failed(error),
        };
        let mut text = format!("Drawn as the chat will show it: {width:.0} points wide, {:.0} high.", preview.height);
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
        if all.is_empty() {
            text.push_str(if covered { "\nNo format problems." } else { "\nNo problems: html_render can show it." });
        } else {
            text.push_str(&format!("\n{}\nhtml_render refuses a page with format problems; fix them first.", problems_text(&all)));
        }
        use base64::Engine as _;
        ToolResult::ok(text).with_image("image/png", base64::engine::general_purpose::STANDARD.encode(preview.png))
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
    string("The visual in the explainer format (strict-subset HTML; inline <svg>; <pre class=\"mermaid\">; <figure> programs with Plotly-style f.plot or Chart.js-style f.chart): its content, or a whole HTML document. visual_format has the reference.")
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "visual_format",
            category: Category::App,
            effect: Effect::Reads,
            description: "The reference for visuals (html_preview, html_render), whose parts copy APIs you know: HTML (a strict subset), LaTeX math, SVG shapes and inline <svg>, Plotly.js (f.plot) and Chart.js (f.chart) charts, Mermaid diagrams (<pre class=\"mermaid\">); plus figure programs with controls and animation. Read it once before your first visual in a chat.",
            schema: || (json!({}), &[]),
            title: |_: &Args, running| if running { "Reading the visual format" } else { "Read the visual format" }.into(),
            run: visual_format,
        },
        Tool {
            name: "html_preview",
            category: Category::App,
            effect: Effect::Reads,
            description: "Check a visual before html_render: draws it as the chat will (natively, in the app's theme) and returns a picture, its height, each figure program's controls or error, and any format problems. Fix what it reports, then html_render.",
            schema: || (json!({ "html": html_arg(), "title": string("Optional: the visual's title."), "width": integer("Points wide, 240 to 1600. Default 676, the reply column.", 240) }), &["html"]),
            title: |_: &Args, running| if running { "Previewing a visual" } else { "Previewed a visual" }.into(),
            run: html_preview,
        },
        Tool {
            name: "html_render",
            category: Category::App,
            effect: Effect::Shows,
            description: "Show a finished visual (chart, diagram, interactive figure, table) inline in this chat, above your final reply. Check it with html_preview first. Your reply adds what the visual doesn't already show, without describing it.",
            schema: || (json!({ "html": html_arg(), "title": string("A short name for the visual.") }), &["html", "title"]),
            title: |args: &Args, running| format!("{} {}", if running { "Showing" } else { "Showed" }, args.text("title").unwrap_or_else(|| "a visual".into())),
            run: html_render,
        },
    ]
}
