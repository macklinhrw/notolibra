//! Readings: web pages made into a lesson's source note, and the checks a
//! source note must pass (docs/learn-readings.md). `scripts/learn/readings.mjs`
//! reads each page's snapshot with the app's Save page script and hands the
//! results here (the `reading` program); everything here is a pure function
//! of that input, so the same snapshots always give the same note.
//!
//! The note keeps what the librarian wrote above the marker line (its
//! properties, title, description and use in the lesson) and is rebuilt
//! below it: a contents list, then each page as a `##` section under the
//! title its `pages` entry gives, with a source line, its headings moved
//! under that section, its code blocks labelled, and its pictures stored in
//! the vault by hash.

use std::collections::{BTreeMap, BTreeSet};

use markdown::NodeKind;
use serde::{Deserialize, Serialize};

use crate::note::Extracted;

/// Where the generated part starts: everything from this heading on is
/// rebuilt; the librarian's header above it is kept. (A `%%` comment would
/// say so, but the app draws comments as text in reading view.)
pub const CONTENTS: &str = "## Contents";

/// What `readings.mjs build` sends.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BuildInput {
    /// The note's file name without `.md`.
    pub name: String,
    /// The note as it is now.
    pub note: String,
    /// Where pictures go, vault-relative (`…/Research/Sources/attachments`).
    pub attachments: String,
    /// Short name for picture files (the note's first alias, `S16`), else `name`.
    pub prefix: String,
    pub pages: Vec<PageInput>,
    /// Links elsewhere in the vault into this note's headings.
    pub inbound: Vec<Inbound>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct PageInput {
    pub url: String,
    pub title: String,
    /// The language for code blocks the page leaves unlabelled.
    pub code: Option<String>,
    pub retrieved: Option<String>,
    /// Paragraphs and headings to leave out, by their whole text (a
    /// sidebar's "On This Page" that `drop` can't reach).
    pub drop_text: Vec<String>,
    /// Problems to accept: a rule (`figure-dropped`), or a rule and part of
    /// what it found (`figure-dropped:logo.png`).
    pub allow: Vec<String>,
    pub extracted: Extracted,
    /// The page's large pictures as drawn (for `figure-dropped`).
    pub pictures: Vec<Picture>,
    /// Problems preparing the page (a `select` or `drop` matching nothing).
    pub prepare_problems: Vec<String>,
    /// Paragraphs of the page's main part (15 words or more, as drawn)
    /// that the reading doesn't hold, and how many there were.
    pub lost_prose: Vec<LostProse>,
    pub prose_count: usize,
    /// Pictures the snapshot holds: address to content hash and type.
    pub images: BTreeMap<String, StoredImage>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct StoredImage {
    pub sha256: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub src: String,
    pub alt: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct LostProse {
    pub text: String,
    /// Where it is in the page (`section#comments div.body`), for `drop`.
    pub r#where: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Inbound {
    /// What follows `#` in the link.
    pub fragment: String,
    /// The notes holding such a link, vault-relative.
    pub from: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Problem {
    pub rule: &'static str,
    pub severity: Severity,
    /// The page (1-based) it concerns, when it concerns one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    /// The note's line (1-based), when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Serialize)]
pub struct Built {
    pub text: String,
    /// Broken links into the note that mean one of its headings.
    pub link_fixes: Vec<LinkFix>,
    pub words: usize,
    /// Pictures to write: vault path and content hash.
    pub images: Vec<ImageOut>,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct ImageOut {
    pub path: String,
    pub sha256: String,
}

/// Builds the note from its pages and checks it.
pub fn build(input: &BuildInput) -> Built {
    let mut problems = Vec::new();
    let (header, _) = split(&input.note);
    let dates: BTreeSet<&str> = input.pages.iter().filter_map(|p| p.retrieved.as_deref()).collect();
    let header = converted_line(header, &dates.into_iter().collect::<Vec<_>>().join(", "));
    let prefix = if input.prefix.trim().is_empty() { input.name.as_str() } else { input.prefix.trim() };

    let mut sections = Vec::new();
    let mut images = BTreeSet::new();
    for (i, page) in input.pages.iter().enumerate() {
        let n = i + 1;
        for problem in &page.prepare_problems {
            push(
                &mut problems,
                page,
                Problem {
                    rule: "prepare",
                    severity: Severity::Error,
                    page: Some(n),
                    line: None,
                    message: format!("{problem}; fix the page's select or drop."),
                },
            );
        }
        let converted = crate::convert(&page.extracted.content, Some(&page.url));
        let mut body = drawn_footnotes(&page_body(&converted.markdown, page), n);
        // Pictures: stored by hash beside the note, else left at their address.
        for url in &converted.images {
            match page.images.get(url) {
                Some(stored) => match extension(&stored.kind, url) {
                    Some(ext) => {
                        let path = format!(
                            "{}/{} {}.{ext}",
                            input.attachments.trim_end_matches('/'),
                            prefix,
                            &stored.sha256[..12.min(stored.sha256.len())]
                        );
                        body = replace_image(&body, url, &path);
                        images.insert(ImageOut { path, sha256: stored.sha256.clone() });
                    }
                    None => push(
                        &mut problems,
                        page,
                        Problem {
                            rule: "image-remote",
                            severity: Severity::Warning,
                            page: Some(n),
                            line: None,
                            message: format!("{url} isn't a picture type the app shows ({}); it stays a link to the web.", stored.kind),
                        },
                    ),
                },
                None => push(
                    &mut problems,
                    page,
                    Problem {
                        rule: "image-remote",
                        severity: Severity::Warning,
                        page: Some(n),
                        line: None,
                        message: format!("{url} wasn't in the snapshot; it stays a link to the web. Capture again to store it."),
                    },
                ),
            }
        }
        // Figures the page shows that the reading left out.
        for picture in &page.pictures {
            if !converted.images.iter().any(|u| same_image(u, &picture.src)) {
                let what = if picture.alt.is_empty() { String::new() } else { format!(" (\"{}\")", picture.alt) };
                push(
                    &mut problems,
                    page,
                    Problem {
                        rule: "figure-dropped",
                        severity: Severity::Error,
                        page: Some(n),
                        line: None,
                        message: format!(
                            "the page shows a {}×{} picture{what} that the reading left out: {}. Wrap its part of the page in select, or allow it if it isn't content.",
                            picture.width, picture.height, picture.src
                        ),
                    },
                );
            }
        }
        // Paragraphs the page shows that the reading dropped.
        for lost in &page.lost_prose {
            push(
                &mut problems,
                page,
                Problem {
                    rule: "prose-dropped",
                    severity: Severity::Error,
                    page: Some(n),
                    line: None,
                    message: format!(
                        "the reading dropped (all or part of) \"{}\" ({}). If it's the site's, not the article's, drop it; if it's the article's, keep its part with select.",
                        snippet(&lost.text),
                        lost.r#where
                    ),
                },
            );
        }
        // Text lost between the extracted HTML and the Markdown.
        // (Formulas left out of both: TeX's words aren't the HTML's.)
        let source_words = html_words(&without_between(&page.extracted.content, "<math", "</math>"));
        let kept = words_outside_math(&converted.markdown);
        if source_words > 50 && (kept as f64) < source_words as f64 * 0.97 {
            push(
                &mut problems,
                page,
                Problem {
                    rule: "text-lost",
                    severity: Severity::Error,
                    page: Some(n),
                    line: None,
                    message: format!(
                        "the Markdown has {kept} words of the {source_words} the reading found; the converter dropped some (web_note::markdown)."
                    ),
                },
            );
        }
        sections.push(section(page, &body));
    }

    let contents = contents(input, &sections);
    let mut text = String::new();
    text.push_str(header.trim_end());
    text.push_str("\n\n");
    text.push_str(&contents);
    for section in &sections {
        text.push('\n');
        text.push_str(section.trim_end());
        text.push('\n');
    }
    let (header_part, generated) = split(&text);
    let text = format!("{header_part}{}", fewer_escapes(generated));
    let (_, generated) = split(&text);
    let start_line = text[..text.len() - generated.len()].lines().count();
    let mut checked = check_text(&text, &input.inbound);
    // Rules about pages' content apply below the marker only; the header is the librarian's.
    checked.retain(|p| p.line.is_none_or(|line| line > start_line) || matches!(p.rule, "inbound-anchor" | "link-anchor"));
    for problem in checked {
        let page = problem.line.and_then(|line| page_of_line(&text, line, &input.pages));
        match page {
            Some(index) => push(&mut problems, &input.pages[index], Problem { page: Some(index + 1), ..problem }),
            None => problems.push(problem),
        }
    }
    let link_fixes = link_fixes(&text, &input.inbound);
    // Only the pictures the note still shows (a later step can drop one's line).
    let images = images.into_iter().filter(|image| text.contains(&format!("![[{}]]", image.path))).collect();
    Built { words: words(generated), link_fixes, text, images, problems }
}

/// Adds `problem` unless the page allows it.
fn push(problems: &mut Vec<Problem>, page: &PageInput, problem: Problem) {
    let allowed = page.allow.iter().any(|allow| match allow.split_once(':') {
        Some((rule, part)) => rule == problem.rule && problem.message.contains(part),
        None => allow == problem.rule,
    });
    if !allowed {
        problems.push(problem);
    }
}

/// The note's header and its generated part, from its `## Contents` (or,
/// in notes made before this, `## Sections`) on.
pub fn split(note: &str) -> (&str, &str) {
    let mut offset = 0;
    for line in note.split_inclusive('\n') {
        let bare = line.trim_end();
        if bare == "## Sections" || bare == CONTENTS {
            return (&note[..offset], &note[offset..]);
        }
        offset += line.len();
    }
    (note, "")
}

/// The header with its `- **Converted:**` line saying how the note is made.
fn converted_line(header: &str, dates: &str) -> String {
    let line = format!(
        "- **Converted:** {dates}, by `scripts/learn/readings.mjs`: each page frozen as drawn, read with the app's Save page reading and converted with its converter. Headings are the page's own, so a range can be cited as a heading link; pictures are stored in `attachments/`. Everything from Contents on is rebuilt from the pages listed in the properties (url, title, code, select, drop, drop_text): change those, not the text."
    );
    let mut out = String::new();
    let mut done = false;
    for piece in header.split_inclusive('\n') {
        if piece.starts_with("- **Converted:**") {
            if !done {
                out.push_str(&line);
                out.push('\n');
                done = true;
            }
        } else {
            out.push_str(piece);
        }
    }
    // A header ending in a rule (`---`) before the old pages loses it.
    let trimmed = out.trim_end();
    let trimmed = trimmed.strip_suffix("\n---").unwrap_or(trimmed);
    trimmed.to_owned()
}

/// One page's Markdown under its section: the title headings dropped, the
/// rest moved under `###`, never skipping a level; code blocks labelled;
/// navigation links ("Next: …") dropped; pictures with alt text captioned.
fn page_body(markdown: &str, page: &PageInput) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let fences = fence_mask(&lines);
    // Headings (outside code) with their levels.
    let heading = |i: usize| -> Option<(usize, &str)> {
        if fences[i] {
            return None;
        }
        let line = lines[i];
        let hashes = line.bytes().take_while(|&b| b == b'#').count();
        ((1..=6).contains(&hashes) && line[hashes..].starts_with(' ')).then(|| (hashes, line[hashes..].trim()))
    };
    let next_content = |i: usize| (i + 1..lines.len()).find(|&j| !lines[j].trim().is_empty());
    let titles = [normalized(&page.title), normalized(&page.extracted.title)];
    let drop_text: Vec<String> = page.drop_text.iter().map(|t| normalized(t)).collect();
    let mut dropped = vec![false; lines.len()];
    for i in 0..lines.len() {
        let bare = visible_text(lines[i].trim_start_matches('#').trim());
        if !fences[i] && !bare.is_empty() && drop_text.contains(&normalized(&bare)) {
            dropped[i] = true;
        }
    }
    let mut seen_text = false;
    for i in 0..lines.len() {
        if dropped[i] {
            continue;
        }
        if let Some((level, text)) = heading(i) {
            let next = next_content(i).and_then(heading);
            // An eyebrow: a small heading straight over a bigger one.
            let eyebrow = next.is_some_and(|(next_level, _)| next_level < level);
            // The page's own title, before any text.
            // (Or contained in it: "Addressing Cascading Failures" under "Ch. 22
            // Addressing Cascading Failures".)
            let title = !seen_text
                && titles
                    .iter()
                    .any(|t| !t.is_empty() && (normalized(text) == *t || t.contains(&normalized(text)) && normalized(text).len() > 8));
            if eyebrow && !seen_text || title {
                dropped[i] = true;
                continue;
            }
        } else if !lines[i].trim().is_empty() {
            seen_text = true;
        }
    }
    let min_level = (0..lines.len()).filter(|&i| !dropped[i]).filter_map(heading).map(|(l, _)| l).min().unwrap_or(3);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut previous = 2;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if dropped[i] {
            i += 1;
            continue;
        }
        if let Some((level, text)) = heading(i) {
            let wanted = (level + 3 - min_level).min(6);
            let level = wanted.min(previous + 1);
            previous = level;
            out.push(format!("{} {}", "#".repeat(level), text));
        } else if !fences[i] && (line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~")) {
            let indent = &line[..line.len() - line.trim_start().len()];
            let marker: String = line.trim_start().chars().take_while(|&c| c == '`' || c == '~').collect();
            let info = line.trim_start()[marker.len()..].trim();
            if info.is_empty() {
                let body: Vec<&str> = lines[i + 1..].iter().take_while(|l| !l.trim_start().starts_with(marker.as_str())).copied().collect();
                match guess_language(&body).map(str::to_owned).or_else(|| page.code.clone()) {
                    Some(code) => out.push(format!("{indent}{marker}{code}")),
                    None => out.push(line.to_owned()),
                }
            } else {
                out.push(line.to_owned());
            }
        } else if !fences[i] && is_navigation(line) {
            // "Next: …", "← Previous" links between a site's pages.
        } else if !fences[i] && is_lone_image(line) && !line.contains("![]") {
            out.push(line.to_owned());
            let next = next_content(i).map(|j| lines[j]);
            let alt = &line[2..line.find("](").unwrap_or(2)];
            let captioned = next.is_some_and(|n| n.starts_with('*') && n.ends_with('*'));
            if !alt.trim().is_empty() && !captioned {
                out.push(String::new());
                out.push(format!("*{}*", decode_entities(alt.trim())));
            }
        } else if !fences[i] && is_repeated_caption(&out, line) {
            // The page's own caption line under a picture captioned already.
        } else if !fences[i] {
            out.push(tidy_line(line));
        } else {
            out.push(line.to_owned());
        }
        i += 1;
    }
    tidy(&out.join("\n"))
}

/// A code block's language when its first lines (after `//` comments)
/// leave no doubt: an HTTP request or response, JSON, GraphQL, Protocol Buffers, SQL, a Python prompt or
/// definition, Go, a shell command. Else the page's `code`.
fn guess_language(body: &[&str]) -> Option<&'static str> {
    // Leading `//` and `#` comments say nothing about the language.
    let start = body.iter().position(|l| {
        let l = l.trim();
        !l.is_empty() && !l.starts_with("//")
    })?;
    let body = &body[start..];
    let first = body[0].trim();
    let word = first.split_whitespace().next().unwrap_or("");
    let text = body.join("\n");
    if first.starts_with("HTTP/1") || first.starts_with("HTTP/2") {
        return Some("http");
    }
    if ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"].contains(&word)
        && first.split_whitespace().nth(1).is_some_and(|p| p.starts_with('/') || p.starts_with("http"))
    {
        return Some("http");
    }
    if (first.starts_with('{') || first.starts_with('['))
        && (serde_json::from_str::<serde_json::Value>(&text).is_ok() || text.contains("\":"))
    {
        return Some("json");
    }
    if ["query", "mutation", "subscription", "fragment", "type", "input", "schema", "enum", "interface"].contains(&word)
        && first.ends_with('{')
        && text.contains(':')
    {
        return Some("graphql");
    }
    if (["service", "message"].contains(&word) && first.ends_with('{') && (text.contains("rpc ") || text.contains(" = 1;")))
        || first.starts_with("syntax = \"proto")
    {
        return Some("protobuf");
    }
    let upper = first.to_ascii_uppercase();
    if ["SELECT ", "INSERT INTO", "UPDATE ", "DELETE FROM", "CREATE TABLE", "CREATE INDEX", "ALTER TABLE", "WITH "]
        .iter()
        .any(|k| upper.starts_with(k))
    {
        return Some("sql");
    }
    if first.starts_with(">>> ")
        || first.starts_with("def ")
        || first.starts_with("class ") && first.ends_with(':')
        || first.starts_with("import ") && !first.contains(';')
        || first.starts_with("from ") && first.contains(" import ")
    {
        return Some("python");
    }
    if first.starts_with("package ") || first.starts_with("func ") && first.ends_with('{') {
        return Some("go");
    }
    if first.starts_with("$ ") || ["npm", "npx", "pip", "cargo", "git", "curl", "brew", "claude"].contains(&word) && body.len() <= 6 {
        return Some("shell");
    }
    None
}

/// A line of text made easier to read where escapes would show: a citation
/// link's escaped brackets dropped (`[\\[All12\\]](…)` → `[All12](…)`), a
/// `<placeholder>` written as code, entities a site encoded twice decoded.
fn tidy_line(line: &str) -> String {
    let mut out = code_out_of_links(&line.replace("[\\[", "[").replace("\\]](", "]("));
    // A pseudocode comment as a paragraph (`\# compute randomized key`): in
    // italics, where its `#` needs no escape to stay text.
    if let Some(rest) = out.strip_prefix("\\# ")
        && !rest.contains('*')
        && !rest.trim().is_empty()
    {
        out = format!("*# {}*", rest.trim_end());
    }
    // `\<role>`: a placeholder, which as text needs its escape shown.
    while let Some(at) = out.find("\\<") {
        let rest = &out[at + 2..];
        let Some(end) = rest.find('>') else { break };
        let inner = &rest[..end];
        if !inner.starts_with(|c: char| c.is_alphabetic())
            || inner.len() > 40
            || !inner.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        {
            break;
        }
        out = format!("{}`<{inner}>`{}", &out[..at], &rest[end + 1..]);
    }
    if out.contains("\\&#") || out.contains("\\&\\#") || out.contains("\\&quot;") || out.contains("\\&amp;") {
        out = decode_entities(&out);
    }
    out
}

/// A line's text as drawn: links as their text, escapes as their
/// characters (for `drop_text`).
fn visible_text(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        match (tail.find("]("), tail.find(')')) {
            (Some(middle), Some(_)) if !tail[1..middle].contains('[') => {
                out.push_str(&tail[1..middle]);
                let after = &tail[middle + 2..];
                rest = after.find(')').map_or("", |end| &after[end + 1..]);
            }
            _ => {
                out.push('[');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    unescape(&out)
}

/// `line` repeats the caption just written (`*X*`, then `X`).
fn is_repeated_caption(out: &[String], line: &str) -> bool {
    let last = out.iter().rev().find(|l| !l.trim().is_empty());
    last.is_some_and(|l| {
        let l = l.trim();
        l.len() > 2
            && l.starts_with('*')
            && l.ends_with('*')
            && normalized(&l[1..l.len() - 1]) == normalized(line.trim())
            && !line.trim().is_empty()
    })
}

/// Link text without code spans' backticks (`` [`dict`](…) `` → `[dict](…)`):
/// the app draws link text as plain text, backticks and all.
fn code_out_of_links(line: &str) -> String {
    if !line.contains('`') || !line.contains("](") {
        return line.to_owned();
    }
    let tree = markdown::parse(line);
    // Each link's text: from after its `[` to its closing `]`.
    let mut labels: Vec<(usize, usize)> = Vec::new();
    for node in tree.iter().filter(|n| n.kind() == NodeKind::Link && n.child(NodeKind::URL).is_some()) {
        let marks: Vec<_> = node.children_of(NodeKind::LinkMark).collect();
        if marks.len() >= 2 && &line[marks[0].from() as usize..marks[0].to() as usize] == "[" {
            labels.push((marks[0].to() as usize, marks[1].from() as usize));
        }
    }
    let mut out = line.to_owned();
    for (from, to) in labels.into_iter().rev() {
        let label = out[from..to].replace('`', "");
        out.replace_range(from..to, &label);
    }
    out
}

/// `&#39;`, `&#x27;`, `&quot;`, `&apos;`, `&amp;`, `&lt;`, `&gt;` (escaped
/// or not) as their characters: text a site encoded twice.
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        let escaped = rest[..at].ends_with('\\');
        out.push_str(&rest[..if escaped { at - 1 } else { at }]);
        let tail = &rest[at..];
        let end = tail.find(';').filter(|&e| e <= 8);
        let decoded = end.and_then(|e| {
            let name = tail[1..e].replace("\\#", "#");
            let name = name.as_str();
            let c = match name {
                "quot" => Some('"'),
                "apos" => Some('\''),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((c, e + 1))
        });
        match decoded {
            Some((c, length)) if !matches!(c, '<' | '>' | '&') => {
                out.push(c);
                rest = &tail[length..];
            }
            _ => {
                if escaped {
                    out.push('\\');
                }
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Footnotes as the app draws them (it has no `[^1]` footnotes): each mark
/// a superscript number linking to its note, `[[#^p2-fn1|¹]]`, and the
/// notes under **Notes** at the page's end, each a block with that id.
fn drawn_footnotes(body: &str, page: usize) -> String {
    let lines: Vec<&str> = body.lines().collect();
    let fences = fence_mask(&lines);
    // The definitions, in order, with their continuation lines joined.
    let mut definitions: Vec<(String, String)> = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let definition = (!fences[i]).then(|| line.strip_prefix("[^")).flatten().and_then(|rest| rest.split_once("]: "));
        if let Some((label, text)) = definition {
            let mut text = text.trim().to_owned();
            while i + 1 < lines.len()
                && (lines[i + 1].starts_with("    ")
                    || lines[i + 1].trim().is_empty() && lines.get(i + 2).is_some_and(|l| l.starts_with("    ")))
            {
                i += 1;
                if !lines[i].trim().is_empty() {
                    text.push(' ');
                    text.push_str(lines[i].trim());
                }
            }
            definitions.push((label.to_owned(), text));
        } else {
            kept.push(line);
        }
        i += 1;
    }
    if definitions.is_empty() && !body.contains("[^") {
        return body.to_owned();
    }
    let number = |label: &str| definitions.iter().position(|(l, _)| l == label).map(|k| k + 1);
    let mut out: Vec<String> = Vec::with_capacity(kept.len() + definitions.len() * 2 + 2);
    let kept_fences = fence_mask(&kept);
    for (j, line) in kept.iter().enumerate() {
        if kept_fences[j] || !line.contains("[^") {
            out.push((*line).to_owned());
            continue;
        }
        let mut text = String::with_capacity(line.len());
        let mut rest = *line;
        while let Some(at) = rest.find("[^") {
            text.push_str(&rest[..at]);
            let tail = &rest[at + 2..];
            match tail.find(']').filter(|&end| end > 0 && !tail[..end].contains([' ', '['])) {
                Some(end) => {
                    let label = &tail[..end];
                    match number(label) {
                        Some(k) => text.push_str(&format!("[[#^p{page}-fn{k}|{}]]", superscript(k))),
                        None => text.push_str(&superscript_label(label)),
                    }
                    rest = &tail[end + 1..];
                }
                None => {
                    text.push_str("[^");
                    rest = tail;
                }
            }
        }
        text.push_str(rest);
        out.push(text);
    }
    let mut body = out.join("\n").trim_end().to_owned();
    if !definitions.is_empty() {
        body.push_str("\n\n**Notes**\n");
        for (k, (_, text)) in definitions.iter().enumerate() {
            body.push_str(&format!("\n{} {} ^p{page}-fn{}\n", superscript(k + 1), text, k + 1));
        }
        return body;
    }
    body.push('\n');
    body
}

fn superscript(n: usize) -> String {
    n.to_string().chars().map(|c| ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][c.to_digit(10).unwrap_or(0) as usize]).collect()
}

fn superscript_label(label: &str) -> String {
    if label.bytes().all(|b| b.is_ascii_digit()) { superscript(label.parse().unwrap_or(0)) } else { format!("⁽{label}⁾") }
}

/// Which lines are inside fenced code (the fences included).
fn fence_mask(lines: &[&str]) -> Vec<bool> {
    let mut mask = vec![false; lines.len()];
    let mut open: Option<String> = None;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        match &open {
            Some(marker) => {
                mask[i] = true;
                if trimmed.starts_with(marker.as_str()) && trimmed.trim_end().chars().all(|c| c == marker.chars().next().unwrap()) {
                    open = None;
                }
            }
            None => {
                if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                    let marker: String = trimmed.chars().take_while(|&c| c == '`' || c == '~').collect();
                    if marker.len() >= 3 {
                        // The opening line itself is reported as outside, so it can be relabelled.
                        open = Some(marker);
                    }
                }
            }
        }
    }
    mask
}

/// A paragraph that is only a link between a site's pages.
fn is_navigation(line: &str) -> bool {
    let line = line.trim();
    if !(line.starts_with('[') && line.ends_with(')')) || line.matches("](").count() != 1 {
        return false;
    }
    let text = line[1..line.find("](").unwrap_or(1)].trim().to_lowercase();
    let text = text.trim_start_matches(['←', '→', '«', '»', ' ']);
    ["next", "previous", "prev ", "prev:", "back to "].iter().any(|start| text.starts_with(start))
}

fn is_lone_image(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("![") && line.ends_with(')') && line.matches("](").count() == 1
}

/// Blank runs collapsed to one blank line; a trailing newline.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() && blank > 0 {
            out.push('\n');
        }
        blank = 0;
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// `![alt](url)` (as the converter writes `url`) to `![[path]]`, its alt
/// kept as the caption page_body wrote.
fn replace_image(body: &str, url: &str, path: &str) -> String {
    let destination = crate::markdown::destination(url);
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("![") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(middle) = tail.find("](") else {
            out.push_str(tail);
            return out;
        };
        let after = &tail[middle + 2..];
        if after.starts_with(destination.as_ref()) && after[destination.len()..].starts_with(')') && !tail[..middle].contains('\n') {
            out.push_str(&format!("![[{path}]]"));
            rest = &after[destination.len() + 1..];
        } else {
            out.push_str("![");
            rest = &tail[2..];
        }
    }
    out.push_str(rest);
    out
}

fn section(page: &PageInput, body: &str) -> String {
    let e = &page.extracted;
    let mut source =
        format!("[{}]({})", crate::markdown::escape(e.title.trim()).replace(['[', ']'], ""), crate::markdown::destination(&page.url));
    if e.title.trim().is_empty() {
        source = format!("<{}>", page.url);
    }
    let mut parts = vec![source];
    let author = without_trailing_date(e.author.trim());
    for value in [e.site.trim(), author] {
        let value: &str = value;
        if !value.is_empty() && !parts.iter().any(|p| p.contains(value)) {
            parts.push(crate::markdown::escape(value));
        }
    }
    if let Some(date) = published(&e.published) {
        parts.push(format!("published {date}"));
    }
    if let Some(date) = &page.retrieved {
        parts.push(format!("retrieved {date}"));
    }
    format!("## {}\n\n> [!quote] Source\n> {}\n\n{}", page.title.trim(), parts.join(" · "), body.trim_end())
}

/// A byline without the date a site glued to it ("CoinbaseJul 13, 2026").
fn without_trailing_date(author: &str) -> &str {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let year = author.len() >= 4 && author[author.len() - 4..].bytes().all(|b| b.is_ascii_digit());
    if !year {
        return author;
    }
    let cut = MONTHS.iter().filter_map(|m| author.rfind(m)).max();
    match cut {
        Some(at) if author.len() - at <= 20 && author[at..].contains(", ") => author[..at].trim_end_matches([' ', ',', '·', '|']),
        _ => author,
    }
}

fn published(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let bytes = raw.as_bytes();
    let iso =
        bytes.len() >= 10 && bytes[..10].iter().enumerate().all(|(i, b)| if i == 4 || i == 7 { *b == b'-' } else { b.is_ascii_digit() });
    iso.then(|| raw[..10].to_owned())
}

/// `## Contents`: each page and its `###` headings, as heading links.
fn contents(input: &BuildInput, sections: &[String]) -> String {
    let mut out = format!("{CONTENTS}\n\n");
    for (page, section) in input.pages.iter().zip(sections) {
        out.push_str(&format!("- {}\n", heading_link(page.title.trim())));
        let lines: Vec<&str> = section.lines().collect();
        let fences = fence_mask(&lines);
        for (i, line) in lines.iter().enumerate() {
            if !fences[i]
                && let Some(text) = line.strip_prefix("### ")
            {
                out.push_str(&format!("  - {}\n", heading_link(text.trim())));
            }
        }
    }
    out
}

/// A link to a heading, shown as its text (`[[#Heading|Heading]]`; the app
/// shows a bare `[[#Heading]]` with its `#`). A heading with characters a wiki
/// link can't hold (`[ ] | # ^`) is linked by its slug, which the app also
/// matches, and shown as written.
fn heading_link(heading: &str) -> String {
    let shown: String = heading.replace('\\', "");
    if shown.contains(['[', ']', '|', '#', '^']) {
        let label: String = shown.chars().filter(|c| !matches!(c, '[' | ']' | '|')).collect();
        format!("[[#{}|{}]]", note_model::anchors::slug(&shown), label.trim())
    } else {
        format!("[[#{shown}|{shown}]]")
    }
}

/// Which page a line of the built note belongs to.
fn page_of_line(text: &str, line: usize, pages: &[PageInput]) -> Option<usize> {
    let mut current = None;
    for (n, l) in text.lines().enumerate() {
        if n + 1 > line {
            break;
        }
        if let Some(title) = l.strip_prefix("## ") {
            current = pages.iter().position(|p| p.title.trim() == title.trim());
        }
    }
    current
}

fn normalized(text: &str) -> String {
    note_model::anchors::normalized(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn same_image(a: &str, b: &str) -> bool {
    let strip = |u: &str| u.split(['?', '#']).next().unwrap_or(u).to_owned();
    a == b || strip(a) == strip(b)
}

fn extension(kind: &str, url: &str) -> Option<&'static str> {
    let by_type = match kind.split(';').next().unwrap_or("").trim() {
        "image/svg+xml" => Some("svg"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/avif" => Some("avif"),
        _ => None,
    };
    by_type.or_else(|| {
        let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
        ["svg", "png", "jpg", "jpeg", "gif", "webp", "avif"]
            .into_iter()
            .find(|ext| path.ends_with(&format!(".{ext}")))
            .map(|ext| if ext == "jpeg" { "jpg" } else { ext })
    })
}

/// `text` without each `open`…`close` span.
fn without_between(text: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        let after = &rest[start + open.len()..];
        match after.find(close) {
            Some(end) => rest = &after[end + close.len()..],
            None => {
                rest = after;
                break;
            }
        }
        out.push(' ');
    }
    out.push_str(rest);
    out
}

/// Words in Markdown outside its formulas (as the app's parser finds them).
fn words_outside_math(markdown: &str) -> usize {
    let tree = markdown::parse(markdown);
    let mut text = markdown.to_owned();
    let mut spans: Vec<(usize, usize)> = tree
        .iter()
        .filter(|n| matches!(n.kind(), NodeKind::InlineMath | NodeKind::MathBlock))
        .map(|n| (n.from() as usize, n.to() as usize))
        .collect();
    spans.sort();
    spans.dedup();
    for (from, to) in spans.into_iter().rev() {
        if to <= text.len() {
            text.replace_range(from..to, " ");
        }
    }
    words(&text)
}

fn words(text: &str) -> usize {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).count()
}

/// Words in HTML's text (tags dropped, entities as one word break).
fn html_words(html: &str) -> usize {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    words(&text)
}

// ---- escapes -----------------------------------------------------------

/// `markdown` without the backslash escapes it doesn't need. The app draws
/// an escape's backslash (live and reading view alike), so `\[Optional\]`
/// reads as written; the converter escapes every character that could be
/// syntax somewhere. Each escape is dropped only when the app's parser then
/// reads its block the same (the same nodes over the same text) and the
/// character can't start the vault's own syntax there (a `#tag`, `[[link]]`,
/// `%%comment%%` or `^block-id`, which the parser doesn't know).
pub fn fewer_escapes(markdown: &str) -> String {
    let mut text = markdown.to_owned();
    // Top-level blocks, last first, so earlier offsets stay valid.
    let tree = markdown::parse(&text);
    // `[label]` with no definition draws as text; with definitions it may not.
    let definitions = tree.iter().any(|n| n.kind() == NodeKind::LinkReference);
    let blocks: Vec<(usize, usize)> = tree.root().children().map(|n| (n.from() as usize, n.to() as usize)).collect();
    for &(from, to) in blocks.iter().rev() {
        let block = text[from..to].to_owned();
        let lighter = block_fewer_escapes(&block, definitions);
        if lighter != block {
            text.replace_range(from..to, &lighter);
        }
    }
    text
}

fn block_fewer_escapes(block: &str, definitions: bool) -> String {
    let mut current = block.to_owned();
    let mut signature = render_signature(&current, definitions);
    let mut at = current.len();
    loop {
        let tree = markdown::parse(&current);
        // The last escape before `at`, outside code.
        let escape = tree.iter().filter(|n| n.kind() == NodeKind::Escape && (n.from() as usize) < at).map(|n| n.from() as usize).max();
        let Some(pos) = escape else { break };
        at = pos;
        if !vault_safe(&current, pos) {
            continue;
        }
        let mut candidate = current.clone();
        candidate.remove(pos);
        let candidate_signature = render_signature(&candidate, definitions);
        if candidate_signature == signature {
            current = candidate;
            signature = candidate_signature;
        }
    }
    current
}

/// Whether dropping the backslash at `pos` (before an ASCII punctuation
/// character) can't make the vault's own syntax, which the parser doesn't see.
fn vault_safe(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let c = bytes[pos + 1];
    let before = if pos == 0 { b' ' } else { bytes[pos - 1] };
    let after = bytes.get(pos + 2).copied().unwrap_or(b' ');
    match c {
        // A tag: `#` at a word's start before a tag character.
        b'#' => !(before.is_ascii_whitespace() || before == b'(' || pos == 0) || after.is_ascii_whitespace() || after == b'#',
        b'[' | b']' => before != c && after != c && !(c == b'[' && before == b'!'),
        b'%' => before != b'%' && after != b'%',
        b'^' => !after.is_ascii_alphanumeric(),
        b'=' => before != b'=' && after != b'=',
        b'(' | b')' => before != c && after != c,
        _ => true,
    }
}

/// What the app draws for `text`: each node's kind over its text, escapes
/// read as the characters they stand for. A `[label]` link with no address
/// draws as its text when the note defines no references.
fn render_signature(text: &str, definitions: bool) -> Vec<(NodeKind, String)> {
    let tree = markdown::parse(text);
    let plain_link = |n: &markdown::Node| n.kind() == NodeKind::Link && n.child(NodeKind::URL).is_none();
    tree.iter()
        .filter(|n| n.kind() != NodeKind::Escape)
        .filter(|n| {
            definitions
                || !(plain_link(n)
                    || matches!(n.kind(), NodeKind::LinkMark | NodeKind::LinkLabel) && n.parent().is_some_and(|p| plain_link(&p)))
        })
        .map(|n| (n.kind(), unescape(&text[n.from() as usize..n.to() as usize])))
        .collect()
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|n| n.is_ascii_punctuation()) {
            continue;
        }
        out.push(c);
    }
    out
}

// ---- checks ------------------------------------------------------------

/// The checks every source note must pass, whoever wrote it.
pub fn check_text(text: &str, inbound: &[Inbound]) -> Vec<Problem> {
    let tree = markdown::parse(text);
    let mut problems = Vec::new();
    let line_of = |offset: usize| text[..offset.min(text.len())].matches('\n').count() + 1;
    let body_start = frontmatter_end(text);

    // Code and math: what text rules skip.
    let mut code: Vec<(usize, usize)> = Vec::new();
    let mut previous_heading = 0usize;
    for node in tree.iter() {
        let (from, to) = (node.from() as usize, node.to() as usize);
        if from < body_start {
            continue;
        }
        match node.kind() {
            NodeKind::FencedCode => {
                code.push((from, to));
                if node.child(NodeKind::CodeInfo).is_none() {
                    problems.push(Problem {
                        rule: "code-language",
                        severity: Severity::Error,
                        page: None,
                        line: Some(line_of(from)),
                        message:
                            "a code block has no language, so it isn't highlighted; give the page `code:` (or the block its language)."
                                .into(),
                    });
                }
            }
            NodeKind::CodeBlock
            | NodeKind::InlineCode
            | NodeKind::InlineMath
            | NodeKind::MathBlock
            | NodeKind::Comment
            | NodeKind::CommentBlock => code.push((from, to)),
            // `\|` in a table row is the cell's own `|` (GFM), drawn as such.
            NodeKind::Escape
                if text[from..to].ends_with('|')
                    && node.ancestors().any(|a| a.kind() == NodeKind::TableRow || a.kind() == NodeKind::TableHeader) => {}
            NodeKind::Escape => problems.push(Problem {
                rule: "visible-escape",
                severity: Severity::Warning,
                page: None,
                line: Some(line_of(from)),
                message: format!("the app shows this escape's backslash: {}", snippet(around(text, from))),
            }),
            NodeKind::HTMLBlock | NodeKind::HTMLTag => problems.push(Problem {
                rule: "html",
                severity: Severity::Error,
                page: None,
                line: Some(line_of(from)),
                message: format!("raw HTML shows as text: {}", snippet(&text[from..to])),
            }),
            kind if heading_level(kind) > 0 => {
                let level = heading_level(kind);
                let title = text[from..to].trim_start_matches('#').trim();
                if title.is_empty() {
                    problems.push(Problem {
                        rule: "heading-empty",
                        severity: Severity::Error,
                        page: None,
                        line: Some(line_of(from)),
                        message: "an empty heading.".into(),
                    });
                }
                if previous_heading > 0 && level > previous_heading + 1 {
                    problems.push(Problem {
                        rule: "heading-skip",
                        severity: Severity::Error,
                        page: None,
                        line: Some(line_of(from)),
                        message: format!("a level-{level} heading under a level-{previous_heading} one: the outline skips a level."),
                    });
                }
                previous_heading = level;
            }
            NodeKind::Paragraph => {
                let paragraph = &text[from..to];
                let lines: Vec<&str> = paragraph.lines().collect();
                let hard_breaks = lines.iter().filter(|l| l.ends_with('\\')).count();
                if lines.first().is_some_and(|l| l.starts_with(">>>") || l.starts_with("\\>\\>\\>") || l.starts_with("$ "))
                    || hard_breaks >= 3
                {
                    problems.push(Problem {
                        rule: "code-as-text",
                        severity: Severity::Error,
                        page: None,
                        line: Some(line_of(from)),
                        message: format!("code written as a paragraph: {}", snippet(paragraph)),
                    });
                }
                let plain = paragraph.trim();
                let short = words(plain) <= 12;
                let lower = plain.to_lowercase();
                if short && CHROME.iter().any(|p| lower.contains(p)) && !in_ranges(&code, from) {
                    problems.push(Problem {
                        rule: "site-chrome",
                        severity: Severity::Error,
                        page: None,
                        line: Some(line_of(from)),
                        message: format!(
                            "the site's own controls or navigation, not reading: \"{}\"; drop it with the page's drop.",
                            snippet(plain)
                        ),
                    });
                }
            }
            NodeKind::Link => {
                let label = &text[from..to];
                if label.starts_with('[') && label.split("](").next().is_some_and(|t| t.contains('`')) {
                    problems.push(Problem {
                        rule: "code-in-link",
                        severity: Severity::Warning,
                        page: None,
                        line: Some(line_of(from)),
                        message: format!("the app draws a link's text as written, backticks and all: {}", snippet(label)),
                    });
                }
            }
            NodeKind::Table => {
                let columns = text[from..to].lines().next().map_or(0, |l| l.trim().trim_matches('|').split('|').count());
                if columns > 6 {
                    problems.push(Problem {
                        rule: "table-wide",
                        severity: Severity::Warning,
                        page: None,
                        line: Some(line_of(from)),
                        message: format!("a table of {columns} columns may be cramped in a note."),
                    });
                }
            }
            _ => {}
        }
    }

    // Footnotes, which the app draws as their raw `[^1]`.
    for (offset, _) in find_all(text, &["[^"]) {
        let after = &text[offset + 2..];
        let label = after.split(']').next().unwrap_or("");
        if offset >= body_start
            && !in_ranges(&code, offset)
            && !label.is_empty()
            && label.len() < 20
            && !label.contains([' ', '\n'])
            && after.len() > label.len()
        {
            problems.push(Problem { rule: "footnote-syntax", severity: Severity::Error, page: None, line: Some(line_of(offset)), message: format!("the app draws `[^{label}]` as text: write it as a linked superscript and a note with a block id (as readings do), or as text.") });
        }
    }
    // Gaps where inline code or a link was dropped: "(using )", "( , )".
    for (offset, gap) in find_all(text, &[" ()", " )", "(, ", "( ,"]) {
        // ` )` only after a lone word in its parentheses ("(using )"): an
        // author's own spacing ("topk( log(eps) / p )", "$f(x)$ )") isn't a gap.
        let lone_word = || {
            let before = &text[..offset];
            before.rfind('(').is_some_and(|open| {
                let inside = &before[open + 1..];
                !inside.is_empty() && !inside.contains(char::is_whitespace) && !inside.contains(['$', '`'])
            })
        };
        if gap == " )" && !lone_word() {
            continue;
        }
        if offset >= body_start && !in_ranges(&code, offset) {
            problems.push(Problem {
                rule: "text-gap",
                severity: Severity::Error,
                page: None,
                line: Some(line_of(offset)),
                message: format!(
                    "\"{gap}\" in the text: something inside was dropped (a code span or link): {}",
                    snippet(around(text, offset))
                ),
            });
        }
    }

    // Heading links inside the note, and links from elsewhere into it.
    for (offset, fragment) in wiki_fragments(text) {
        if offset >= body_start && !in_ranges(&code, offset) && note_model::anchors::anchor(text, &tree, &fragment).is_none() {
            problems.push(Problem {
                rule: "link-anchor",
                severity: Severity::Error,
                page: None,
                line: Some(line_of(offset)),
                message: format!("[[#{fragment}]] matches no heading in this note."),
            });
        }
    }
    for link in inbound {
        if note_model::anchors::anchor(text, &tree, &link.fragment).is_none() {
            problems.push(Problem { rule: "inbound-anchor", severity: Severity::Error, page: None, line: None, message: format!("#{} matches no heading, and is linked from {}; keep that heading (the page's title or the page's own) or update the links.", link.fragment, link.from.join(", ")) });
        }
    }
    problems.sort_by_key(|p| (p.line.unwrap_or(0), p.rule));
    problems
}

/// A link into a note that matches none of its headings, and the heading it
/// means: the only one equal to it with case, quote style, punctuation and
/// spacing left out (`#What We Measure  Three Baseline Signals` is
/// `### What We Measure: Three Baseline Signals`).
#[derive(Debug, Serialize, PartialEq)]
pub struct LinkFix {
    pub fragment: String,
    pub heading: String,
    pub from: Vec<String>,
}

pub fn link_fixes(text: &str, inbound: &[Inbound]) -> Vec<LinkFix> {
    let tree = markdown::parse(text);
    let loose = |s: &str| -> String {
        let folded: String = s
            .chars()
            .map(|c| match c {
                '’' | '‘' | '`' => '\'',
                '“' | '”' => '"',
                c => c,
            })
            .collect();
        folded.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
    };
    let headings: Vec<String> = tree
        .iter()
        .filter(|n| heading_level(n.kind()) > 0)
        .map(|n| text[n.from() as usize..n.to() as usize].trim_start_matches('#').trim().replace('\\', ""))
        .collect();
    let mut fixes = Vec::new();
    for link in inbound {
        if note_model::anchors::anchor(text, &tree, &link.fragment).is_some() {
            continue;
        }
        let want = loose(&link.fragment);
        let matches: Vec<&String> = headings.iter().filter(|h| loose(h) == want).collect();
        if let [heading] = matches.as_slice()
            && !heading.contains(['[', ']', '|', '#', '^'])
        {
            fixes.push(LinkFix { fragment: link.fragment.clone(), heading: (*heading).clone(), from: link.from.clone() });
        }
    }
    fixes
}

/// Short paragraphs with these are a site's controls or navigation.
const CHROME: &[&str] = &[
    "reading progress",
    "ask tutor",
    "leave a comment",
    "leave them in the comments",
    "sign up",
    "sign in to",
    "log in to",
    "subscribe to",
    "share this",
    "was this page helpful",
    "was this article helpful",
    "edit this page",
    "copy code",
    "copy link",
    "skip to content",
    "skip to main content",
    "on this page",
    "table of contents",
    "cookie",
    "upgrade to premium",
    "unlock premium",
];

fn heading_level(kind: NodeKind) -> usize {
    match kind {
        NodeKind::ATXHeading1 | NodeKind::SetextHeading1 => 1,
        NodeKind::ATXHeading2 | NodeKind::SetextHeading2 => 2,
        NodeKind::ATXHeading3 => 3,
        NodeKind::ATXHeading4 => 4,
        NodeKind::ATXHeading5 => 5,
        NodeKind::ATXHeading6 => 6,
        _ => 0,
    }
}

fn frontmatter_end(text: &str) -> usize {
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        return 4 + end + 5;
    }
    0
}

fn in_ranges(ranges: &[(usize, usize)], offset: usize) -> bool {
    ranges.iter().any(|&(from, to)| (from..to).contains(&offset))
}

fn find_all<'a>(text: &str, needles: &[&'a str]) -> Vec<(usize, &'a str)> {
    let mut found = Vec::new();
    for needle in needles {
        let mut start = 0;
        while let Some(at) = text[start..].find(needle) {
            found.push((start + at, *needle));
            start += at + needle.len();
        }
    }
    found.sort();
    found
}

fn wiki_fragments(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(at) = text[start..].find("[[#") {
        let from = start + at;
        let rest = &text[from + 3..];
        if let Some(end) = rest.find("]]") {
            let inner = &rest[..end];
            let fragment = inner.split('|').next().unwrap_or(inner);
            if !fragment.contains('\n') {
                out.push((from, fragment.to_owned()));
            }
        }
        start = from + 3;
    }
    out
}

fn around(text: &str, offset: usize) -> &str {
    let from = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let to = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
    &text[from..to]
}

fn snippet(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 90 { format!("{}…", one.chars().take(90).collect::<String>()) } else { one }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(content: &str) -> PageInput {
        PageInput {
            url: "https://example.com/guide/delivery".into(),
            title: "Delivery Framework".into(),
            code: Some("python".into()),
            retrieved: Some("2026-11-03".into()),
            extracted: Extracted {
                content: content.into(),
                title: "Delivery Framework | Example".into(),
                site: "Example".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn input(pages: Vec<PageInput>) -> BuildInput {
        BuildInput {
            name: "S16 Example".into(),
            prefix: "S16".into(),
            attachments: "Sources/attachments".into(),
            note: "---\ntype: source\n---\n# S16 — Example\n\nWhat it is.\n\n- **Converted:** 2026-11-02, from the page HTML (trafilatura).\n- **Use in the lesson:** track 3.\n\n## Sections\n\nold\n".into(),
            pages,
            inbound: Vec::new(),
        }
    }

    #[test]
    fn keeps_the_header_and_lays_out_the_pages() {
        let built = build(&input(vec![page(
            "<h6>Guide</h6><h1>Delivery Framework</h1><p>Intro words here.</p><h2>Requirements</h2><p>Some.</p><h4>Deep</h4><p>More.</p><pre><code>x = 1</code></pre><p><a href=\"/next\">Next: How to Prepare</a></p>",
        )]));
        let text = &built.text;
        assert!(
            text.starts_with(
                "---\ntype: source\n---\n# S16 — Example\n\nWhat it is.\n\n- **Converted:** 2026-11-03, by `scripts/learn/readings.mjs`"
            ),
            "{text}"
        );
        assert!(text.contains("- **Use in the lesson:** track 3.\n\n## Contents"), "{text}");
        assert!(
            text.contains("## Contents\n\n- [[#Delivery Framework|Delivery Framework]]\n  - [[#Requirements|Requirements]]\n"),
            "{text}"
        );
        assert!(text.contains("## Delivery Framework\n\n> [!quote] Source\n> [Delivery Framework | Example](https://example.com/guide/delivery) · retrieved 2026-11-03\n\nIntro words here.\n\n### Requirements\n\nSome.\n\n#### Deep\n\nMore.\n\n```python\nx = 1\n```\n"), "{text}");
        assert!(!text.contains("Guide") && !text.contains("Next:") && !text.contains("old"), "{text}");
        assert_eq!(built.problems, vec![], "{text}");
        // The same input, the same note; and building it again keeps it.
        let again = build(&BuildInput {
            note: built.text.clone(),
            ..input(vec![page(
                "<h6>Guide</h6><h1>Delivery Framework</h1><p>Intro words here.</p><h2>Requirements</h2><p>Some.</p><h4>Deep</h4><p>More.</p><pre><code>x = 1</code></pre><p><a href=\"/next\">Next: How to Prepare</a></p>",
            )])
        });
        assert_eq!(again.text, built.text);
    }

    #[test]
    fn pictures_are_stored_and_captioned_and_dropped_ones_reported() {
        let mut p = page(
            "<p>Text before it.</p><figure><img src=\"/a.svg?v=1\" alt=\"The flow\"><figcaption>The flow</figcaption></figure><p><img src=\"/b.png\" alt=\"A chart\"></p>",
        );
        p.images.insert(
            "https://example.com/a.svg?v=1".into(),
            StoredImage { sha256: "abcdef0123456789".into(), kind: "image/svg+xml".into() },
        );
        p.images.insert("https://example.com/b.png".into(), StoredImage { sha256: "0011223344556677".into(), kind: "image/png".into() });
        p.pictures.push(Picture { src: "https://example.com/c.png".into(), alt: "Lost".into(), width: 600, height: 300 });
        let built = build(&input(vec![p]));
        assert!(built.text.contains("![[Sources/attachments/S16 abcdef012345.svg]]\n\n*The flow*\n"), "{}", built.text);
        assert!(built.text.contains("![[Sources/attachments/S16 001122334455.png]]\n\n*A chart*\n"), "{}", built.text);
        assert_eq!(built.images.len(), 2);
        assert_eq!(built.problems.iter().map(|p| p.rule).collect::<Vec<_>>(), ["figure-dropped"]);
        let mut allowed = page("<p>x</p>");
        allowed.pictures.push(Picture { src: "https://example.com/logo.png".into(), ..Default::default() });
        allowed.allow.push("figure-dropped:logo.png".into());
        assert!(build(&input(vec![allowed])).problems.is_empty());
    }

    #[test]
    fn unlabelled_code_gets_its_obvious_language() {
        assert_eq!(guess_language(&["POST /v1/tweets", "body: {"]), Some("http"));
        assert_eq!(guess_language(&["{", "  \"events\": [...],", "}"]), Some("json"));
        assert_eq!(guess_language(&["query {", "  event(id: \"123\") {"]), Some("graphql"));
        assert_eq!(guess_language(&["service TicketService {", "  rpc GetEvent(A) returns (B);"]), Some("protobuf"));
        assert_eq!(guess_language(&["SELECT * FROM t"]), Some("sql"));
        assert_eq!(guess_language(&[">>> c = Counter()"]), Some("python"));
        assert_eq!(guess_language(&["// Instead of GET /events/123", "getEvent(eventId: \"123\")"]), None);
        assert_eq!(guess_language(&["// Shorten a URL", "POST /urls", "{"]), Some("http"));
        assert_eq!(guess_language(&["HTTP/1.1 429 Too Many Requests"]), Some("http"));
        assert_eq!(guess_language(&["func exampleRpcCall(client pb.ExampleClient) *pb.Response {"]), Some("go"));
    }

    #[test]
    fn lines_read_without_visible_escapes() {
        assert_eq!(tidy_line("industry [\\[All12\\]](https://x.y/a#All12) and"), "industry [All12](https://x.y/a#All12) and");
        assert_eq!(tidy_line("- What do you know about \\<role> and why?"), "- What do you know about `<role>` and why?");
        assert_eq!(tidy_line("the interviewer\\&#39;s confidence"), "the interviewer's confidence");
        assert_eq!(tidy_line("the interviewer\\&\\#39;s confidence"), "the interviewer's confidence");
        assert_eq!(tidy_line("a \\< b and c > d"), "a \\< b and c > d");
        assert_eq!(without_trailing_date("CoinbaseJul 13, 2026"), "Coinbase");
        assert_eq!(tidy_line("\\# Keep around the largest $e_i$"), "*# Keep around the largest $e_i$*");
        assert_eq!(without_trailing_date("Evan King, Stefan Mai"), "Evan King, Stefan Mai");
        assert_eq!(visible_text("[Company](https://a/b) [Engineering](https://a/c)"), "Company Engineering");
        assert_eq!(
            tidy_line("A `Counter` is a [`dict`](https://x.y/#dict) and [`a` or `b`](u)"),
            "A `Counter` is a [dict](https://x.y/#dict) and [a or b](u)"
        );
        assert_eq!(
            tidy_line("see [`round(x[, n])`](https://d/f#round) and [picks up `Read` rules](https://c/p)"),
            "see [round(x[, n])](https://d/f#round) and [picks up Read rules](https://c/p)"
        );
        let built = build(&input(vec![page(
            "<p>Before.</p><figure><img src=\"/a.png\" alt=\"Flow\"><figcaption>Flow</figcaption></figure><p>Flow</p><p>After.</p>",
        )]));
        assert_eq!(built.text.matches("Flow").count(), 2, "{}", built.text);
    }

    #[test]
    fn footnotes_become_linked_superscripts_and_notes() {
        let body = "Grows by feedback.[^1] And more.[^x]\n\n[^1]: First note,\n    continued.\n[^x]: Second.\n";
        assert_eq!(
            drawn_footnotes(body, 4),
            "Grows by feedback.[[#^p4-fn1|¹]] And more.[[#^p4-fn2|²]]\n\n**Notes**\n\n¹ First note, continued. ^p4-fn1\n\n² Second. ^p4-fn2\n"
        );
        assert!(check_text(&format!("# T\n\n{}", drawn_footnotes(body, 4)), &[]).is_empty());
        assert!(check_text("# T\n\nA[^1]\n\n[^1]: B\n", &[]).iter().any(|p| p.rule == "footnote-syntax"));
    }

    #[test]
    fn escapes_only_where_the_app_needs_them() {
        assert_eq!(fewer_escapes("## \\[Optional\\] Data Flow (\\~5 minutes)\n"), "## [Optional] Data Flow (~5 minutes)\n");
        assert_eq!(fewer_escapes("a \\*b\\* c, 2 \\* 3, snake\\_case\n"), "a \\*b* c, 2 * 3, snake_case\n");
        assert_eq!(fewer_escapes("\\#tag and C\\# and \\[\\[x\\]\\] and 50\\%\n"), "\\#tag and C# and [\\[x]\\] and 50%\n");
        assert_eq!(fewer_escapes("1\\. Not a list\n\n\\- nor this\n"), "1\\. Not a list\n\n\\- nor this\n");
        assert_eq!(fewer_escapes("| a \\| b | c |\n| --- | --- |\n| 1 | 2 |\n"), "| a \\| b | c |\n| --- | --- |\n| 1 | 2 |\n");
    }

    #[test]
    fn checks_what_renders_badly() {
        let note = "---\na: 1\n---\n# T\n\n<div>raw</div>\n\n\\>\\>\\> c = 1\\\nc\\\n1\\\n\n```\nplain\n```\n\n### Skipped\n\nSee [[#Nowhere]] and (using ) here.\n\n[Next: Part 2](https://x.y/2) Ask Tutor\n";
        let rules: Vec<&str> =
            check_text(note, &[Inbound { fragment: "Missing".into(), from: vec!["A.md".into()] }]).iter().map(|p| p.rule).collect();
        for rule in ["html", "code-as-text", "code-language", "heading-skip", "link-anchor", "text-gap", "site-chrome", "inbound-anchor"] {
            assert!(rules.contains(&rule), "{rule} not in {rules:?}");
        }
        let clean = "# T\n\n## A `Counter` objects\n\nSee [[#A Counter objects]].\n\n```python\nf()\n```\n";
        assert_eq!(check_text(clean, &[Inbound { fragment: "a counter objects".into(), from: vec![] }]), vec![]);
        let fixes = link_fixes(
            "# T\n\n### What We Measure: Three Baseline Signals\n\n### Tell Claude what it can’t see\n",
            &[
                Inbound { fragment: "What We Measure  Three Baseline Signals".into(), from: vec!["A.md".into()] },
                Inbound { fragment: "Tell Claude what it can't see".into(), from: vec![] },
            ],
        );
        assert_eq!(
            fixes.iter().map(|f| f.heading.as_str()).collect::<Vec<_>>(),
            ["What We Measure: Three Baseline Signals", "Tell Claude what it can’t see"]
        );
    }
}
