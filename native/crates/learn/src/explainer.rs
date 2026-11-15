//! Explainers in the explainer format (docs/learn-explainer-format.md): the
//! browser runtime the app keeps beside them, and the file check the
//! `check_explainer` tool runs.
//!
//! The vocabulary here mirrors `explainer/explainer.js` (its `TAGS`,
//! `ATTRIBUTES`, `IDS` and `SCRIPT_BANS`); change both together. The runtime
//! also checks what only running the figures shows (colours, style keys,
//! errors), which this check can't.

pub mod doc;
pub mod reading;
pub mod reference;
pub mod svg;
pub mod visual;

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use html5ever::tendril::TendrilSink as _;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// The browser runtime, as built into the app.
pub const RUNTIME: &str = include_str!("../explainer/explainer.js");

/// The figure engine the app runs in QuickJS: `core.js`, then its modules,
/// each with its file name, in the order they are evaluated. The same files
/// in the same order start the browser runtime
/// (`scripts/learn/build_runtime.py`'s `ENGINE`; a test here holds the two
/// together).
pub const ENGINE: &[(&str, &str)] = &[
    ("core.js", include_str!("../explainer/core.js")),
    ("motion.js", include_str!("../explainer/motion.js")),
    ("charts.js", include_str!("../explainer/charts.js")),
    ("kits.js", include_str!("../explainer/kits.js")),
    // 3D scenes (docs/learn-visuals.md, 3D): the module that builds them. The app draws its `scene3d` shape with the `scene3d` crate.
    ("scene3d.js", include_str!("../explainer/scene3d.js")),
];

/// Its file name, beside the explainers.
pub const RUNTIME_FILE: &str = "explainer.js";

/// Writes the runtime into `folder` (made if missing) unless the copy there
/// is already this one. Whether it wrote.
pub fn install_runtime(folder: &Path) -> std::io::Result<bool> {
    let path = folder.join(RUNTIME_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|text| text == RUNTIME) {
        return Ok(false);
    }
    std::fs::create_dir_all(folder)?;
    std::fs::write(&path, RUNTIME)?;
    Ok(true)
}

/// A page using everything format version 4 added, once: drawn by the app's
/// Learn check and by `scripts/learn/explainer_browser.test.mjs`.
pub const V4_SAMPLER: &str = include_str!("../explainer/fixtures/v4-sampler.html");

/// A page of format version 4's 3D: a Three.js scene (a lit mesh, lines,
/// points, a transparent mesh, labels, an orbit) and Plotly's `surface` and
/// `scatter3d`. Drawn, turned and zoomed by the app's Learn check.
pub const V4_3D_SAMPLER: &str = include_str!("../explainer/fixtures/v4-3d-sampler.html");

/// A page of format version 4's motion and layout: GSAP-style tweens and
/// timelines (one with a scrub track), shapes keyed across draws, views and
/// small multiples in a drawing, a wide figure and a grid of blocks. Drawn
/// and acted on by the app's Learn check; it is the gallery of these parts.
pub const V4_MOTION_SAMPLER: &str = include_str!("../explainer/fixtures/v4-motion-sampler.html");

/// A page of every kit: the graph layouts and node shapes, trees, state
/// machines, numbers and space, geometry marks, data structures. One figure
/// per kit: the app's Learn check draws it, and it is the kits' gallery.
pub const V4_KITS_SAMPLER: &str = include_str!("../explainer/fixtures/v4-kits-sampler.html");

/// A page of every chart the format draws: each Plotly trace type and layout
/// feature and each Chart.js type and option `charts.js` reads, written as
/// for the library. Drawn and checked in the engine by
/// `scripts/learn/explainer_charts.test.mjs`; here for the app's checks to
/// draw.
pub const CHARTS_GALLERY: &str = include_str!("../explainer/fixtures/charts-gallery.html");

/// The two visuals a tutor made in the library's first real use (November 9,
/// 2026; docs/learn-visuals.md → From the first real use), as it wrote them:
/// a tensor's sum drawn from 24 rounded boxes placed by hand, and the same as
/// a block of blank cubes whose labels sat on them and whose end state was
/// two small cubes in an empty drawing. Kept as written: the app's Learn
/// check asks that `html_preview` now says what was wrong with each.
pub const CASE_TENSOR_2D_FAULTY: &str = include_str!("../explainer/fixtures/case-tensor-2d-faulty.html");
pub const CASE_TENSOR_3D_FAULTY: &str = include_str!("../explainer/fixtures/case-tensor-3d-faulty.html");
/// A block of 24 cubes a tutor made the next day with the new kit's pieces
/// (`fit`, `f.faceText`, eight `f.label3d`s): turning it lagged and the
/// camera moved in and out as it turned. The app's 3D check orbits it.
pub const CASE_TENSOR_3D_BLOCK: &str = include_str!("../explainer/fixtures/case-tensor-3d-block.html");

/// A lesson's own components, shared by its explainers: functions that
/// draw with `f`, in `Content/components.js`, loaded after the runtime.
pub const COMPONENTS_FILE: &str = "components.js";

/// Whether an HTML file is written in the format (it loads the runtime).
pub fn uses_format(html: &str) -> bool {
    html.contains("src=\"explainer.js\"")
}

/// Whether a page loads its lesson's components.
pub fn uses_components(html: &str) -> bool {
    html.contains("src=\"components.js\"")
}

/// The wiki links in a text: `(target, embed)` for each `[[target]]`,
/// `[[target|shown]]` or `![[…]]`.
fn wiki_targets(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find("[[") {
        let start = at + found;
        let Some(len) = text[start + 2..].find("]]") else { break };
        let body = &text[start + 2..start + 2 + len];
        let target = body.split('|').next().unwrap_or("").trim();
        if !target.is_empty() && !body.contains('[') && !body.contains(']') {
            out.push((target.to_string(), text[..start].ends_with('!')));
        }
        at = start + 2 + len + 2;
    }
    out
}

/// The wiki links an explainer's text makes (not its code or scripts), by
/// their targets (`Note`, `Note#Heading`).
pub fn wiki_links(html: &str) -> Vec<String> {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    let mut out = Vec::new();
    fn walk(node: &Handle, out: &mut Vec<String>) {
        for child in node.children.borrow().iter() {
            match &child.data {
                NodeData::Text { contents } => {
                    out.extend(wiki_targets(&contents.borrow()).into_iter().filter(|(_, embed)| !embed).map(|(t, _)| t))
                }
                NodeData::Element { name, .. } if matches!(name.local.as_ref(), "pre" | "code" | "script" | "style") => {}
                _ => walk(child, out),
            }
        }
    }
    walk(&dom.document, &mut out);
    out.dedup();
    out
}

const COLOUR_CLASSES: &[&str] = &["blue", "green", "red", "cyan", "pink", "violet", "orange", "yellow", "muted"];

/// The palette's hues and neutrals, as figures name them (`core.js`'s
/// `HUES` and `NEUTRALS`).
const HUES: &[&str] = &["blue", "green", "red", "cyan", "pink", "violet", "orange", "yellow"];
const NEUTRALS: &[&str] = &["ink", "muted", "faint", "edge", "line", "bg", "card", "raised"];
const SHADES: &[&str] = &["50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950"];
/// `f.scale`'s names (Plotly's).
const SCALES: &[&str] =
    &["Viridis", "Plasma", "Inferno", "Magma", "Cividis", "Turbo", "Blues", "Greens", "Reds", "Greys", "RdBu", "PiYG", "Spectral"];
const MARKERS: &[&str] = &["arrow", "dot", "bar"];

/// What `f` has: the engine's methods (a test here reads them from the
/// engine's files), and the names docs/learn-visuals.md gives the phases
/// still to come, so a page written for them is stopped by the engine,
/// which names what it has, not here.
pub(crate) const METHODS: &[&str] = &[
    // core.js
    "line",
    "arrow",
    "bentArrow",
    "polyArrow",
    "rect",
    "circle",
    "ellipse",
    "path",
    "polyline",
    "polygon",
    "text",
    "math",
    "group",
    "image",
    "label",
    "textbox",
    "scale",
    "linearGradient",
    "radialGradient",
    "hatch",
    "button",
    "slider",
    "choice",
    "toggle",
    "input",
    "stepper",
    "play",
    "readout",
    "code",
    "panel",
    "legend",
    "checked",
    "after",
    "every",
    "clearTimers",
    "ref",
    "measure",
    "size",
    "num",
    "width",
    "height",
    "callout",
    "chips",
    "axes",
    "curve",
    // charts.js
    "plot",
    "chart",
    // motion.js: GSAP's tweens and timelines
    "to",
    "from",
    "fromTo",
    "set",
    "timeline",
    "ease",
    // kits.js: layout, then the kits (`timeAxis` is events on a time axis: GSAP has `timeline`)
    "view",
    "grid",
    "graph",
    "tree",
    "stateMachine",
    "numberLine",
    "matrix",
    "vector",
    "vectorField",
    "grid2d",
    "contour",
    "area",
    "parametric",
    "polar",
    "angle",
    "rightAngle",
    "brace",
    "dimension",
    "arc",
    "tick",
    "cells",
    "stack",
    "queue",
    "linkedList",
    "table",
    "timeAxis",
    "sequence",
    "tensor",
    // scene3d.js
    "three",
    "render",
    "orbit",
    "fit",
    "project",
    "label3d",
    "faceText",
    "unproject",
];

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut before: Option<Vec<usize>> = None;
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let mut d = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            // Two letters swapped count once, as in the engine's `distance`.
            if let Some(before) = &before
                && j > 1
                && a[i - 1] == b[j - 2]
                && a[i - 2] == b[j - 1]
            {
                d = d.min(before[j - 2] + 1);
            }
            cur.push(d);
        }
        before = Some(std::mem::replace(&mut prev, cur));
    }
    prev[b.len()]
}

/// "; nearest: a, b" for a name that isn't one of `names` (as the engine's
/// errors say it), or nothing when none is near.
fn nearest(name: &str, names: &[&str]) -> String {
    let lower = name.to_lowercase();
    let mut scored: Vec<(f32, &str)> = names
        .iter()
        .map(|n| {
            let other = n.to_lowercase();
            let d = edit_distance(&lower, &other) as f32;
            let inside = lower.len() >= 3 && other.len() >= 3 && (lower.contains(&other) || other.contains(&lower));
            (if inside { d.min(2.5) } else { d }, *n)
        })
        .collect();
    scored.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.len().cmp(&y.1.len())));
    let limit = (lower.chars().count() as f32 * 0.4).ceil().max(2.);
    let near: Vec<&str> = scored.iter().filter(|s| s.0 <= limit).take(2).map(|s| s.1).collect();
    if near.is_empty() { String::new() } else { format!("; nearest: {}", near.join(", ")) }
}

/// Whether `value` is a colour as figures write one: a palette name, a
/// hue's `-soft` or shade (`blue-200`), any of them with an opacity
/// (`blue/40`), or `none`.
pub fn is_colour(value: &str) -> bool {
    if value == "none" {
        return true;
    }
    let (name, alpha) = match value.split_once('/') {
        Some((name, alpha)) => (name, Some(alpha)),
        None => (value, None),
    };
    if alpha.is_some_and(|a| a.is_empty() || a.parse::<f32>().map_or(true, |n| !(0. ..=100.).contains(&n))) {
        return false;
    }
    HUES.contains(&name)
        || NEUTRALS.contains(&name)
        || name.rsplit_once('-').is_some_and(|(hue, rest)| HUES.contains(&hue) && (rest == "soft" || SHADES.contains(&rest)))
}

/// The string literals a script gives `key` (`fill: 'blue'`, `'marker-end': "arrow"`).
fn literals_of<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices(key) {
        let before = text[..i].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.') {
            continue;
        }
        let rest = text[i + key.len()..].trim_start_matches(['\'', '"']).trim_start();
        let Some(rest) = rest.strip_prefix(':') else { continue };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '\'' | '"')) else { continue };
        if let Some(end) = rest[1..].find(quote) {
            out.push(&rest[1..1 + end]);
        }
    }
    out
}

/// The methods a script calls on `f` (`f.rect(`), each once.
fn methods_called(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for (i, _) in text.match_indices("f.") {
        let before = text[..i].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.' || c == ')' || c == ']') {
            continue;
        }
        let rest = &text[i + 2..];
        let len = rest.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).unwrap_or(rest.len());
        let name = &rest[..len];
        if !name.is_empty() && !name.starts_with('_') && rest[len..].trim_start().starts_with('(') && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The classes a tag may have; `None` for a tag outside the format.
fn classes(tag: &str) -> Option<&'static [&'static str]> {
    Some(match tag {
        "header" | "section" | "h1" | "h2" | "h3" | "h4" | "ol" | "li" | "figcaption" | "script" | "thead" | "tbody" | "details"
        | "summary" | "img" | "hr" | "quiz-link" | "stop-watch" | "term-link" | "a" | "sub" | "sup" | "br" | "kbd" | "s" | "u" => &[],
        "p" => &["kicker", "byline", "note", "legend"],
        "ul" => &["checklist"],
        "aside" => &["definition", "remark", "checkpoint"],
        "div" => &["columns", "card", "grid"],
        "figure" => &["small", "wide"],
        "pre" => &["output", "mermaid"],
        "table" => &["numbers"],
        "tr" => &["current"],
        "th" | "td" | "b" | "strong" | "i" | "em" | "code" | "span" => COLOUR_CLASSES,
        _ => return None,
    })
}

fn attributes(tag: &str) -> &'static [&'static str] {
    match tag {
        "a" => &["href", "download", "data-copy"],
        "img" => &["src", "alt", "width"],
        "th" | "td" => &["colspan", "rowspan"],
        "div" => &["data-widths", "data-columns", "data-gap"],
        "li" => &["data-minutes"],
        "details" => &["open"],
        "quiz-link" => &["skill"],
        "stop-watch" => &["laps"],
        "term-link" => &["term"],
        _ => &[],
    }
}

const IDS: &[&str] = &["section", "figure", "h3", "aside", "details", "pre", "ul", "div", "table", "stop-watch"];

/// What a script may not use, as whole words, and why.
const SCRIPT_BANS: &[(&[&str], &str)] = &[
    (&["document."], "document (figures draw through f)"),
    (&["window."], "window"),
    (&["innerHTML", "querySelector", "querySelectorAll", "getElementById", "createElement"], "the DOM (figures draw through f)"),
    (&["setTimeout", "setInterval", "requestAnimationFrame"], "browser timers (use f.after, f.every or f.play)"),
    (&["localStorage", "sessionStorage"], "browser storage"),
    (&["fetch(", "XMLHttpRequest"], "the network"),
    (&["eval("], "eval"),
];

fn has_word(text: &str, word: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        // A pattern ending in punctuation (`fetch(`, `document.`) needs no boundary after it.
        let open_end = !word.chars().next_back().is_some_and(is_word);
        !before.is_some_and(is_word) && (open_end || !after.is_some_and(is_word))
    })
}

/// A hex colour written as a string in a script (`'#60a5fa'`, `"#fff"`).
fn hex_colour(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for (i, _) in text.match_indices('#') {
        if i == 0 || !matches!(bytes[i - 1], b'\'' | b'"' | b'`') {
            continue;
        }
        let digits = text[i + 1..].bytes().take_while(u8::is_ascii_hexdigit).count();
        if matches!(digits, 3 | 4 | 6 | 8) && text[i + 1 + digits..].starts_with(bytes[i - 1] as char) {
            return Some(text[i..i + 1 + digits].to_string());
        }
    }
    None
}

/// `href="#id"` references in a script's HTML strings (readouts, panels).
fn script_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices("href=") {
        let rest = text[i + 5..].trim_start_matches('\\');
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else { continue };
        let rest = &rest[1..];
        if let Some(id) = rest.strip_prefix('#') {
            let end = id.find(|c: char| c == quote || c == '\\').unwrap_or(id.len());
            out.push(id[..end].to_string());
        }
    }
    out
}

struct Checker {
    problems: Vec<String>,
    ids: HashSet<String>,
    refs: BTreeSet<String>,
    downloads: Vec<String>,
    figures_without_program: usize,
}

impl Checker {
    fn problem(&mut self, where_: impl std::fmt::Display, what: &str) {
        let line = format!("{where_}: {what}");
        if !self.problems.contains(&line) {
            self.problems.push(line);
        }
    }

    fn walk(&mut self, node: &Handle, in_body: bool) {
        for child in node.children.borrow().iter() {
            match &child.data {
                NodeData::Element { name, attrs, .. } => {
                    let tag = name.local.as_ref().to_string();
                    let in_body = in_body || tag == "body";
                    if in_body && tag != "body" {
                        self.element(child, &tag, &attrs.borrow());
                    }
                    self.walk(child, in_body);
                }
                NodeData::Text { contents } if in_body => {
                    for (target, embed) in wiki_targets(&contents.borrow()) {
                        if embed {
                            self.problem(
                                format!("![[{target}]]"),
                                "embeds aren't in the format (link with [[…]], or show a picture with <img>)",
                            );
                        }
                    }
                }
                _ => self.walk(child, in_body),
            }
        }
    }

    fn element(&mut self, node: &Handle, tag: &str, attrs: &[html5ever::Attribute]) {
        let Some(allowed) = classes(tag) else {
            self.problem(format!("<{tag}>"), "isn't in the format");
            return;
        };
        let attr = |name: &str| attrs.iter().find(|a| a.name.local.as_ref() == name).map(|a| a.value.to_string());
        let class = attr("class").unwrap_or_default();
        for c in class.split_whitespace() {
            if !allowed.contains(&c) && !(tag == "code" && c.starts_with("language-")) {
                self.problem(format!("<{tag} class=\"{c}\">"), "isn't a class the format has");
            }
        }
        for a in attrs {
            let name = a.name.local.as_ref();
            if name == "class" || attributes(tag).contains(&name) {
                continue;
            }
            if name == "id" {
                if IDS.contains(&tag) {
                    self.ids.insert(a.value.to_string());
                    continue;
                }
                self.problem(format!("<{tag} id>"), &format!("ids go on {}", IDS.join(", ")));
                continue;
            }
            let why = if name == "style" { "styles are the format's own (use its classes)" } else { "isn't an attribute the format has" };
            self.problem(format!("<{tag} {name}>"), why);
        }
        if tag == "aside" && class.trim().is_empty() {
            self.problem("<aside>", "needs class=\"definition\", \"remark\" or \"checkpoint\"");
        }
        if tag == "ul" && class.split_whitespace().any(|c| c == "checklist") && attr("id").is_none() {
            self.problem("<ul class=\"checklist\">", "needs an id (its ticks are saved under it)");
        }
        if tag == "a"
            && let Some(href) = attr("href")
        {
            match (href.strip_prefix('#'), attr("download").is_some()) {
                (Some(id), true) => self.downloads.push(id.to_string()),
                (None, true) => self.problem("<a download>", "must point at the id of a <pre> on the page"),
                (Some(id), false) if text_of(node).trim().is_empty() => {
                    self.refs.insert(id.to_string());
                }
                _ => {}
            }
        }
        if tag == "figure" {
            let has = |want: &[&str]| {
                node.children
                    .borrow()
                    .iter()
                    .any(|c| matches!(&c.data, NodeData::Element { name, .. } if want.contains(&name.local.as_ref())))
            };
            if !has(&["script", "table", "pre", "img"]) {
                self.figures_without_program += 1;
            }
        }
        if tag == "script" {
            let text = text_of(node);
            if text.trim().is_empty() {
                return;
            }
            let figure = node
                .parent
                .take()
                .inspect(|p| node.parent.set(Some(p.clone())))
                .and_then(|p| p.upgrade())
                .is_some_and(|p| matches!(&p.data, NodeData::Element { name, .. } if name.local.as_ref() == "figure"));
            let where_ = if figure { "a figure's script" } else { "the page's script" };
            self.script(where_, &text);
            if figure && !has_word(&text, "figure") {
                self.problem(where_, "never calls figure(…)");
            }
            for id in script_refs(&text) {
                self.refs.insert(id);
            }
        }
    }
}

impl Checker {
    /// What a script (a figure's, the page's, the lesson's components) may not use.
    fn script(&mut self, where_: &str, text: &str) {
        for (words, what) in SCRIPT_BANS {
            if words.iter().any(|w| has_word(text, w)) {
                self.problem(where_, &format!("uses {what}"));
            }
        }
        // Charts take colours as Plotly and Chart.js code writes them and draw the palette's nearest.
        let charts = text.contains("f.plot(") || text.contains("f.chart(");
        if let Some(hex) = hex_colour(text).filter(|_| !charts) {
            self.problem(where_, &format!("writes the colour {hex} (use the palette's names: blue, green, muted, …)"));
        }
        // What the engine would report or stop on once the figure runs, where the file already shows it.
        for name in methods_called(text) {
            if !METHODS.contains(&name) {
                self.problem(
                    where_,
                    &format!(
                        "calls f.{name}, which isn't in the format{}",
                        nearest(name, METHODS).replace("nearest: ", "nearest: f.").replace(", ", ", f.")
                    ),
                );
            }
        }
        if !charts {
            for key in ["fill", "stroke"] {
                for value in literals_of(text, key) {
                    if !is_colour(value) {
                        let palette: Vec<&str> = HUES.iter().chain(NEUTRALS).copied().collect();
                        self.problem(where_, &format!("{key} \"{value}\" isn't a colour of the palette{} (the palette's names, shades as blue-200, opacity as blue/40)", nearest(value.split('/').next().unwrap_or(value), &palette)));
                    }
                }
            }
        }
        for key in ["font-family", "fontFamily"] {
            for value in literals_of(text, key) {
                if !["mono", "sans", "serif"].contains(&value) {
                    self.problem(where_, &format!("font-family \"{value}\" isn't mono, sans or serif"));
                }
            }
        }
        for key in ["marker-end", "marker-start", "markerEnd", "markerStart"] {
            for value in literals_of(text, key) {
                if !MARKERS.contains(&value) {
                    self.problem(where_, &format!("a marker \"{value}\" isn't arrow, dot or bar"));
                }
            }
        }
        for (i, _) in text.match_indices("f.scale(") {
            let rest = text[i + 8..].trim_start();
            if let Some(quote) = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))
                && let Some(end) = rest[1..].find(quote)
            {
                let name = &rest[1..1 + end];
                if !SCALES.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                    self.problem(
                        where_,
                        &format!(
                            "f.scale(\"{name}\") isn't a colour scale the format has{} (it has {})",
                            nearest(name, SCALES),
                            SCALES.join(", ")
                        ),
                    );
                }
            }
        }
    }
}

fn text_of(node: &Handle) -> String {
    let mut out = String::new();
    fn collect(node: &Handle, out: &mut String) {
        for child in node.children.borrow().iter() {
            match &child.data {
                NodeData::Text { contents } => out.push_str(&contents.borrow()),
                _ => collect(child, out),
            }
        }
    }
    collect(node, &mut out);
    out
}

/// The problems of an explainer file, as the browser runtime would list
/// them before running its figures (empty: none).
pub fn check(html: &str) -> Vec<String> {
    check_with(html, None)
}

/// [`check`], with the lesson's `components.js` (when the page loads it).
pub fn check_with(html: &str, components: Option<&str>) -> Vec<String> {
    let mut checker =
        Checker { problems: Vec::new(), ids: HashSet::new(), refs: BTreeSet::new(), downloads: Vec::new(), figures_without_program: 0 };
    if !uses_format(html) {
        checker.problem("the head", "must load the runtime: <script src=\"explainer.js\"></script>");
    }
    if !html.contains("<title>") {
        checker.problem("the head", "needs a <title>");
    }
    if html.contains("<style") {
        checker.problem("<style>", "isn't in the format (the look is the format's)");
    }
    if uses_components(html) {
        match components {
            Some(text) => checker.script("the lesson's components.js", text),
            None => checker.problem("the head", "loads components.js, which isn't beside the page"),
        }
    }
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).one(html);
    checker.walk(&dom.document, false);
    for id in std::mem::take(&mut checker.refs) {
        if !checker.ids.contains(&id) {
            checker.problem(format!("<a href=\"#{id}\">"), "points at nothing on the page");
        }
    }
    for id in std::mem::take(&mut checker.downloads) {
        if !checker.ids.contains(&id) {
            checker.problem(format!("<a download href=\"#{id}\">"), "points at nothing on the page");
        }
    }
    if checker.figures_without_program > 0 {
        let n = checker.figures_without_program;
        checker.problem(
            "<figure>",
            &format!(
                "{n} figure{} hold{} no program, table, code or picture",
                if n == 1 { "" } else { "s" },
                if n == 1 { "s" } else { "" }
            ),
        );
    }
    checker.problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r##"<!doctype html>
<meta charset="utf-8">
<title>Limits</title>
<script src="explainer.js"></script>
<header><p class="kicker">Calculus</p><h1>Limits</h1><p class="byline">One line.</p></header>
<div class="columns"><div class="card"><h4>After this page you can</h4><ol><li>say $\lim$</li></ol></div></div>
<section id="idea"><h2>The idea</h2>
<p>See <a href="#fig-a"></a> and <b class="blue">this</b>.</p>
<aside class="definition"><h4>Definition</h4><p>…</p></aside>
<figure id="fig-a"><script>
figure({ width: 300, height: 100 }, f => { f.rect(0, 0, 10, 10, { stroke: 'blue' }); f.readout('<a href="#idea"></a>'); });
</script><figcaption>A box.</figcaption></figure>
<pre id="src"><code class="language-python">print(1)</code></pre>
<p><a download="a.py" href="#src"></a></p>
<ul class="checklist" id="todo"><li data-minutes="3">Do it</li></ul>
<stop-watch laps="Part A"></stop-watch>
<quiz-link>Take the quiz</quiz-link>
</section>
<script>const local = s => `<b class="blue">${s}</b>`;</script>
"##;

    #[test]
    fn a_page_in_the_format_has_no_problems() {
        assert_eq!(check(GOOD), Vec::<String>::new());
    }

    #[test]
    fn what_the_format_lacks_is_listed() {
        let bad = GOOD
            .replace("<p>See", "<p style=\"color:red\">See")
            .replace("<aside class=\"definition\">", "<aside>")
            .replace("f.rect(0, 0, 10, 10, { stroke: 'blue' });", "f.rect(0, 0, 10, 10, { stroke: '#ff0000' }); document.title = 'x';")
            .replace("<a href=\"#fig-a\"></a>", "<a href=\"#nowhere\"></a>")
            .replace("<ul class=\"checklist\" id=\"todo\">", "<ul class=\"checklist\">")
            .replace("</section>", "<marquee>old</marquee><div class=\"two\">x</div></section>");
        let problems = check(&bad);
        let has = |s: &str| problems.iter().any(|p| p.contains(s));
        assert!(has("<p style>: styles are the format's own"), "{problems:?}");
        assert!(has("<aside>: needs class"), "{problems:?}");
        assert!(has("a figure's script: uses document"), "{problems:?}");
        assert!(has("writes the colour #ff0000"), "{problems:?}");
        assert!(has("<a href=\"#nowhere\">: points at nothing"), "{problems:?}");
        assert!(has("<ul class=\"checklist\">: needs an id"), "{problems:?}");
        assert!(has("<marquee>: isn't in the format"), "{problems:?}");
        assert!(has("<div class=\"two\">: isn't a class"), "{problems:?}");
        assert!(!has("idea"), "a reference inside a readout's HTML resolves: {problems:?}");
    }

    #[test]
    fn version_four_is_checked_where_the_file_shows_it() {
        let v4 = GOOD.replace(
            "f.rect(0, 0, 10, 10, { stroke: 'blue' });",
            "const g = f.linearGradient({ stops: [[0, 'blue-200'], [1, 'violet/0']] }); f.rect(0, 0, 10, 10, { fill: g, stroke: 'orange-700/50', shadow: true }); f.image(0, 0, 4, 4, { data: [[0, 1]], scale: f.scale('viridis') }); f.line(0, 0, 9, 9, { 'marker-end': 'arrow', stroke: \"yellow\" }); f.label(5, 5, '<b class=\"orange\">hi</b>', { anchor: 'center' }); f.group({ clip: { circle: [5, 5, 3] } }, () => f.text(0, 0, 'x', { 'font-family': 'serif', fill: 'ink/60' }));",
        ).replace("<b class=\"blue\">this</b>", "<b class=\"orange\">this</b> <span class=\"yellow\">too</span>");
        assert_eq!(check(&v4), Vec::<String>::new());
        let bad = GOOD.replace(
            "f.rect(0, 0, 10, 10, { stroke: 'blue' });",
            "f.heatmap([[1]]); f.rectangle(0, 0, 1, 1, { fill: 'bleu', stroke: 'blue-250' }); f.text(0, 0, 'x', { 'font-family': 'arial', fill: 'red/140' }); f.line(0, 0, 1, 1, { markerEnd: 'arow' }); f.scale('Viridos'); self.f.zzz(); g.f.rect();",
        );
        let problems = check(&bad);
        let has = |s: &str| problems.iter().any(|p| p.contains(s));
        assert!(has("calls f.heatmap, which isn't in the format"), "{problems:?}");
        assert!(has("calls f.rectangle, which isn't in the format; nearest: f.rect"), "{problems:?}");
        assert!(has("fill \"bleu\" isn't a colour of the palette; nearest: blue"), "{problems:?}");
        assert!(has("stroke \"blue-250\" isn't a colour"), "{problems:?}");
        assert!(has("fill \"red/140\" isn't a colour"), "{problems:?}");
        assert!(has("font-family \"arial\" isn't mono, sans or serif"), "{problems:?}");
        assert!(has("a marker \"arow\" isn't arrow, dot or bar"), "{problems:?}");
        assert!(has("f.scale(\"Viridos\") isn't a colour scale the format has; nearest: Viridis"), "{problems:?}");
        assert!(!has("f.zzz") && problems.iter().filter(|p| p.contains("calls f.")).count() == 2, "only f itself is read: {problems:?}");
        // Charts take colours as Plotly and Chart.js write them.
        let chart = GOOD
            .replace("f.rect(0, 0, 10, 10, { stroke: 'blue' });", "f.plot([{ y: [1, 2], fill: 'tozeroy', line: { color: 'tomato' } }]);");
        assert_eq!(check(&chart), Vec::<String>::new());
    }

    /// The page the app's check and the browser's both draw is in the format.
    #[test]
    fn the_version_four_sampler_passes() {
        assert_eq!(check(V4_SAMPLER), Vec::<String>::new());
        assert_eq!(check(V4_3D_SAMPLER), Vec::<String>::new());
        assert_eq!(check(V4_MOTION_SAMPLER), Vec::<String>::new());
        assert_eq!(check(V4_KITS_SAMPLER), Vec::<String>::new());
    }

    /// The charts gallery (Plotly's and Chart.js's own colours and all) is in the format.
    #[test]
    fn the_charts_gallery_passes() {
        assert_eq!(check(CHARTS_GALLERY), Vec::<String>::new());
    }

    #[test]
    fn colours_are_names_shades_and_opacities() {
        for good in ["blue", "blue-soft", "blue-50", "yellow-950", "orange/40", "ink/5", "blue-200/12.5", "none", "raised"] {
            assert!(is_colour(good), "{good}");
        }
        for bad in ["bleu", "blue-250", "ink-200", "ink-soft", "blue/", "blue/140", "#fff", "blue-soft-200", ""] {
            assert!(!is_colour(bad), "{bad}");
        }
    }

    /// The app runs the files the browser runtime starts with, in their order,
    /// and every method they give `f` is one the file check knows.
    #[test]
    fn the_engine_is_the_runtimes_and_its_methods_are_known() {
        let mut at = 0;
        for (name, source) in ENGINE {
            let marker = format!("// ===== {name} =====");
            let found = RUNTIME[at..]
                .find(&marker)
                .unwrap_or_else(|| panic!("explainer.js lacks {name} after the modules before it: run scripts/learn/build_runtime.py"));
            let start = at + found + marker.len();
            assert!(
                RUNTIME[start..].trim_start().starts_with(source.trim_end()),
                "explainer.js's {name} isn't the file's: run scripts/learn/build_runtime.py"
            );
            at = start;
        }
        assert_eq!(ENGINE[0].0, "core.js");
        // The browser runtime has nothing of the engine the app lacks: its other parts are the browser's own (its 3D rasterizer, its host).
        let parts: Vec<&str> = RUNTIME.match_indices("\n// ===== ").filter_map(|(i, _)| RUNTIME[i + 10..].split(" =====").next()).collect();
        let browser: Vec<&&str> = parts.iter().filter(|name| !ENGINE.iter().any(|(engine, _)| engine == *name)).collect();
        assert!(
            browser.iter().all(|name| ["scene3d-raster.js", "browser.js"].contains(name)),
            "explainer.js has parts the app's engine lacks: {browser:?}"
        );
        // f's methods: the core's (its table of topics) and each module's `f.name = …`.
        let core = ENGINE[0].1;
        let table = &core[core.find("const TOPICS = {};").unwrap()..];
        let table = &table[..table.find("})) for").unwrap()];
        let mut names: Vec<String> =
            table.split('\'').skip(1).step_by(2).flat_map(|list| list.split(' ').map(str::to_owned).collect::<Vec<_>>()).collect();
        for (_, source) in &ENGINE[1..] {
            for (i, _) in source.match_indices("    f.") {
                let rest = &source[i + 6..];
                let len = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(0);
                if rest[len..].starts_with(" = ") {
                    names.push(rest[..len].to_owned());
                }
            }
        }
        assert!(names.len() > 45 && names.iter().any(|n| n == "plot") && names.iter().any(|n| n == "graph"), "{names:?}");
        for name in &names {
            assert!(METHODS.contains(&name.as_str()), "f.{name} is in the engine but not in the file check's METHODS");
        }
    }

    #[test]
    fn wiki_links_are_found_in_the_text_and_embeds_flagged() {
        let page = GOOD
            .replace("<p>See", "<p>As in [[Chain rule#Paths|the chain rule]] and [[Backprop]], not <code>[[x]]</code> ![[Pic.png]] See");
        assert_eq!(wiki_links(&page), vec!["Chain rule#Paths".to_string(), "Backprop".to_string()]);
        assert!(check(&page).iter().any(|p| p.starts_with("![[Pic.png]]")), "{:?}", check(&page));
        assert_eq!(wiki_links("<script>f.polyline([['a', 'b']])</script>"), Vec::<String>::new());
    }

    #[test]
    fn a_lessons_components_are_checked_as_scripts() {
        let page = GOOD.replace(
            "<script src=\"explainer.js\"></script>",
            "<script src=\"explainer.js\"></script>\n<script src=\"components.js\"></script>",
        );
        assert!(check_with(&page, Some("function box(f) { f.rect(0, 0, 1, 1); }")).is_empty());
        assert!(
            check_with(&page, Some("function box(f) { document.body.x = 1; }")).iter().any(|p| p.contains("components.js: uses document"))
        );
        assert!(check_with(&page, None).iter().any(|p| p.contains("isn't beside the page")));
    }

    #[test]
    fn a_page_that_doesnt_load_the_runtime_is_told_to() {
        assert!(check("<title>x</title><p>hi</p>").iter().any(|p| p.contains("must load the runtime")));
    }

    #[test]
    fn the_runtime_is_written_once_and_kept_current() {
        let dir = std::env::temp_dir().join(format!("learn-runtime-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(install_runtime(&dir).unwrap());
        assert!(!install_runtime(&dir).unwrap(), "an identical copy isn't rewritten");
        std::fs::write(dir.join(RUNTIME_FILE), "old").unwrap();
        assert!(install_runtime(&dir).unwrap(), "an old copy is replaced");
        assert_eq!(std::fs::read_to_string(dir.join(RUNTIME_FILE)).unwrap(), RUNTIME);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `LEARN_EXPLAINERS=<folder>`: every explainer there passes the check.
    #[test]
    fn explainers_in_a_folder_pass() {
        let Ok(folder) = std::env::var("LEARN_EXPLAINERS") else { return };
        let mut failed = Vec::new();
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "html") {
                // With the lesson's components, when the folder has them.
                let components = std::fs::read_to_string(std::path::Path::new(&folder).join(COMPONENTS_FILE)).ok();
                let problems = check_with(&std::fs::read_to_string(&path).unwrap(), components.as_deref());
                if !problems.is_empty() {
                    failed.push(format!("{}: {problems:?}", path.display()));
                }
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
