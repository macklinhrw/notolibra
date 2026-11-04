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
pub mod svg;
pub mod visual;

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use html5ever::tendril::TendrilSink as _;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// The browser runtime, as built into the app.
pub const RUNTIME: &str = include_str!("../explainer/explainer.js");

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
                NodeData::Text { contents } => out.extend(wiki_targets(&contents.borrow()).into_iter().filter(|(_, embed)| !embed).map(|(t, _)| t)),
                NodeData::Element { name, .. } if matches!(name.local.as_ref(), "pre" | "code" | "script" | "style") => {}
                _ => walk(child, out),
            }
        }
    }
    walk(&dom.document, &mut out);
    out.dedup();
    out
}

const COLOUR_CLASSES: &[&str] = &["blue", "green", "red", "cyan", "pink", "violet", "muted"];

/// The classes a tag may have; `None` for a tag outside the format.
fn classes(tag: &str) -> Option<&'static [&'static str]> {
    Some(match tag {
        "header" | "section" | "h1" | "h2" | "h3" | "h4" | "ol" | "li" | "figcaption" | "script" | "thead" | "tbody" | "details" | "summary" | "img" | "hr" | "quiz-link" | "stop-watch" | "term-link" | "a" | "sub" | "sup" | "br" | "kbd" | "s" | "u" => &[],
        "p" => &["kicker", "byline", "note", "legend"],
        "ul" => &["checklist"],
        "aside" => &["definition", "remark", "checkpoint"],
        "div" => &["columns", "card"],
        "figure" => &["small"],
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
        "div" => &["data-widths"],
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
                            self.problem(format!("![[{target}]]"), "embeds aren't in the format (link with [[…]], or show a picture with <img>)");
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
            let has = |want: &[&str]| node.children.borrow().iter().any(|c| matches!(&c.data, NodeData::Element { name, .. } if want.contains(&name.local.as_ref())));
            if !has(&["script", "table", "pre", "img"]) {
                self.figures_without_program += 1;
            }
        }
        if tag == "script" {
            let text = text_of(node);
            if text.trim().is_empty() {
                return;
            }
            let figure = node.parent.take().inspect(|p| node.parent.set(Some(p.clone()))).and_then(|p| p.upgrade()).is_some_and(|p| matches!(&p.data, NodeData::Element { name, .. } if name.local.as_ref() == "figure"));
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
    let mut checker = Checker { problems: Vec::new(), ids: HashSet::new(), refs: BTreeSet::new(), downloads: Vec::new(), figures_without_program: 0 };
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
        checker.problem("<figure>", &format!("{n} figure{} hold{} no program, table, code or picture", if n == 1 { "" } else { "s" }, if n == 1 { "s" } else { "" }));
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
    fn wiki_links_are_found_in_the_text_and_embeds_flagged() {
        let page = GOOD.replace("<p>See", "<p>As in [[Chain rule#Paths|the chain rule]] and [[Backprop]], not <code>[[x]]</code> ![[Pic.png]] See");
        assert_eq!(wiki_links(&page), vec!["Chain rule#Paths".to_string(), "Backprop".to_string()]);
        assert!(check(&page).iter().any(|p| p.starts_with("![[Pic.png]]")), "{:?}", check(&page));
        assert_eq!(wiki_links("<script>f.polyline([['a', 'b']])</script>"), Vec::<String>::new());
    }

    #[test]
    fn a_lessons_components_are_checked_as_scripts() {
        let page = GOOD.replace("<script src=\"explainer.js\"></script>", "<script src=\"explainer.js\"></script>\n<script src=\"components.js\"></script>");
        assert!(check_with(&page, Some("function box(f) { f.rect(0, 0, 1, 1); }")).is_empty());
        assert!(check_with(&page, Some("function box(f) { document.body.x = 1; }")).iter().any(|p| p.contains("components.js: uses document")));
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
                let problems = check(&std::fs::read_to_string(&path).unwrap());
                if !problems.is_empty() {
                    failed.push(format!("{}: {problems:?}", path.display()));
                }
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
