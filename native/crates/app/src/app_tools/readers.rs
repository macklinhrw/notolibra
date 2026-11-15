//! The reader tools: Electron's `reader_state`, `document_outline`,
//! `read_pdf`, `read_book` and `search_document` (`src/chat/tools/host.ts`
//! and `text.ts`; specs and titles in `src/shared/chat-tools.ts`), and
//! `view_pdf_page`, a page as an image.
//!
//! - **Live state** is read from the open panes on the UI thread: a PDF's
//!   page, labels, outline, selection and text index; a book's position and
//!   selection. A book's saved position stands in when it isn't open.
//! - **Reading** runs on a thread of its own, as it waits on extraction: a
//!   PDF's text from the open pane's text index, else from one built for the
//!   call (`crate::pdf::textindex`, cached on disk), with labels and the
//!   outline from the PDF.js model; a book from its file, section by
//!   section (`epub_engine::plain`).
//! - **Budgets** are Electron's: at most 10 pages and 24,000 characters per
//!   `read_pdf`, 12,000-character parts of a chapter, 30 matches. Citations
//!   are plain links, never highlight fragments (0.2.189).

use super::{Args, Call, Category, Effect, Tool, ToolResult, boolean, integer, ready, string};
use crate::pdf::bytes::PdfBytes;
use crate::pdf::model::{DocumentModel, ModelEvent, OutlineItem, Request, priority};
use crate::pdf::textindex::TextIndex;
use crate::pdf::{engine, render};
use crate::workspace::{PaneWorkspace, TabInfo};
use chat_model::context::{book_citation, pdf_citation};
use epub::package::{Package, TocItem};
use epub_engine::net::BookFiles;
use epub_engine::plain::SectionText;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PAGE_CHUNK: usize = 12_000;
const MAX_PDF_PAGES: usize = 10;
const MAX_MATCHES: usize = 30;
/// A viewed page's long side, in pixels.
const VIEW_SIZE: f64 = 1200.;
/// How long a call waits for PDF text still being extracted.
const READ_WAIT: Duration = Duration::from_secs(60);
const SEARCH_WAIT: Duration = Duration::from_secs(120);
const MARKER: &str = "⟦the reader’s page begins here⟧";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Pdf,
    Epub,
}

fn kind_of(path: &str) -> Option<Kind> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".pdf") {
        Some(Kind::Pdf)
    } else if lower.ends_with(".epub") {
        Some(Kind::Epub)
    } else {
        None
    }
}

/// `%XX` escapes decoded (a `file://` address's path).
fn decode_uri(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], bytes.get(i + 1..i + 3).and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_owned())
}

/// `documentPath`: a vault-relative, absolute or `file://` path, or a bare
/// file name that only one of the vault's PDFs or books has.
fn document_path(vault: &Path, args: &Args, kind: Option<Kind>) -> Result<String, String> {
    let raw = args.text("path").ok_or("Give the vault-relative `path` of a PDF or EPUB.")?;
    let target = decode_uri(raw.strip_prefix("file://").unwrap_or(&raw));
    let root = format!("{}/", vault.display());
    let target = match target.strip_prefix(&root) {
        Some(rest) => rest.to_owned(),
        None => target.strip_prefix("./").or_else(|| target.strip_prefix('/')).unwrap_or(&target).to_owned(),
    };
    let fits = |path: &str| kind_of(path).is_some_and(|found| kind.is_none_or(|wanted| wanted == found));
    if fits(&target) && !target.split('/').any(|part| part.is_empty() || part == "..") && vault.join(&target).is_file() {
        return Ok(target);
    }
    let name = target.rsplit('/').next().unwrap_or(&target).to_lowercase();
    let mut matches: Vec<String> = crate::index::of(vault)
        .catalog_now()
        .map(|catalog| {
            catalog
                .files()
                .filter(|file| fits(&file.path) && file.path.rsplit('/').next().is_some_and(|n| n.to_lowercase() == name))
                .map(|file| file.path.clone())
                .collect()
        })
        .unwrap_or_default();
    matches.sort();
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => Err(format!(
            "No {} at \"{raw}\" in this vault.",
            match kind {
                Some(Kind::Pdf) => "PDF",
                Some(Kind::Epub) => "EPUB book",
                None => "PDF or EPUB",
            }
        )),
        _ => Err(format!("Several files are named {name}: {}. Use the full path.", matches.join(", "))),
    }
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if kind_of(name).is_some() { name[..name.rfind('.').unwrap_or(name.len())].to_owned() } else { name.to_owned() }
}

// ---- text helpers (`text.ts`) ----

/// `clip`: at most `limit` characters, `…` when cut.
fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_owned(),
    }
}

/// `quote`: on one line, clipped.
fn quote(text: &str, limit: usize) -> String {
    clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), limit)
}

/// `pdfPageText`: a page's items (text, ends a line), lines kept.
fn page_text<'a>(items: impl IntoIterator<Item = (&'a str, bool)>) -> String {
    let mut text = String::new();
    for (value, eol) in items {
        text.push_str(value);
        if eol {
            text.push('\n');
        }
    }
    let mut lines: Vec<&str> = text.split('\n').map(|line| line.trim_end_matches([' ', '\t'])).collect();
    // Three or more line breaks become two.
    lines.dedup_by(|b, a| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_owned()
}

/// Case-folded characters, one per character, so indices stay the text's.
fn folded(text: &str) -> Vec<char> {
    text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// `findAll`: where `query` occurs (in characters), case-insensitively, at
/// most `limit` times.
fn find_all(text: &[char], query: &str, limit: usize) -> Vec<usize> {
    let haystack: Vec<char> = text.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let needle = folded(query.trim());
    let mut found = Vec::new();
    if needle.is_empty() {
        return found;
    }
    let mut at = 0;
    while at + needle.len() <= haystack.len() && found.len() < limit {
        if haystack[at..at + needle.len()] == needle[..] {
            found.push(at);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// `snippet`: `…before match after…` on one line.
fn snippet(text: &[char], index: usize, length: usize) -> String {
    const RADIUS: usize = 110;
    let start = index.saturating_sub(RADIUS);
    let end = (index + length + RADIUS).min(text.len());
    let middle: String = text[start..end].iter().collect();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        middle.split_whitespace().collect::<Vec<_>>().join(" "),
        if end < text.len() { "…" } else { "" }
    )
}

/// `pageRange`: the pages `value` names ("12" or "12-14"; at most ten),
/// else the current page.
fn page_range(value: Option<&str>, current: usize, total: usize) -> Result<Vec<usize>, String> {
    let Some(value) = value else { return Ok(vec![current]) };
    let value: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    let number = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<usize>().ok()).flatten();
    let (from, to) = match value.split_once(['-', '–']) {
        Some((from, to)) => (number(from), number(to)),
        None => (number(&value), number(&value)),
    };
    let (Some(from), Some(to)) = (from, to) else { return Err("Give pages as a number or range, such as \"12\" or \"12-14\".".into()) };
    if from < 1 || to < from || from > total {
        return Err(format!("Pages run from 1 to {total}."));
    }
    Ok((from..=to.min(total).min(from + MAX_PDF_PAGES - 1)).collect())
}

/// `readPdf`'s answer: `pages` with their text, within the budget.
fn pdf_pages(
    path: &str,
    total: usize,
    pages: &[usize],
    labels: Option<&[String]>,
    opened: Option<usize>,
    mut text_of: impl FnMut(usize) -> Option<String>,
) -> String {
    let mut out = vec![format!(
        "PDF {path}, {total} pages{}.",
        opened.map(|page| format!(" — the page open in the reader ({page})")).unwrap_or_default()
    )];
    let mut budget = (PAGE_CHUNK * 2) as i64;
    let last = pages.last().copied().unwrap_or(0);
    for &page in pages {
        let label = labels.and_then(|labels| labels.get(page - 1)).filter(|label| **label != page.to_string());
        out.push(format!(
            "--- page {page}{} — cite as [[{path}#page={page}]] ---",
            label.map(|label| format!(" (printed {label})")).unwrap_or_default()
        ));
        let text = text_of(page);
        out.push(match &text {
            Some(text) if !text.is_empty() => clip(text, budget.max(0) as usize),
            Some(_) => "(no selectable text on this page; it may be a scanned image)".into(),
            None => "(the text of this page could not be read yet; try again shortly)".into(),
        });
        budget -= text.map_or(0, |text| text.chars().count()) as i64;
        if budget <= 0 && page < last {
            out.push(format!("[stopped after page {page} to keep this short; continue with pages \"{}-{last}\"]", page + 1));
            break;
        }
    }
    if opened.is_none() && last < total && pages.len() == MAX_PDF_PAGES {
        out.push(format!("[read up to {MAX_PDF_PAGES} pages per call]"));
    }
    out.join("\n")
}

/// A part of a chapter's text from `offset` (else 2,000 characters before
/// the reader's `marker`, else the start), with the marker shown: (start,
/// end, text), in characters.
fn book_part(text: &str, offset: Option<usize>, marker: Option<usize>) -> (usize, usize, String) {
    let chars: Vec<char> = text.chars().collect();
    let start = offset.unwrap_or_else(|| marker.map_or(0, |marker| marker.saturating_sub(2000))).min(chars.len());
    let end = (start + PAGE_CHUNK).min(chars.len());
    let mut body: String = chars[start..end].iter().collect();
    if let Some(marker) = marker.filter(|m| (start..=end).contains(m)) {
        let at = body.char_indices().nth(marker - start).map_or(body.len(), |(i, _)| i);
        body.insert_str(at, MARKER);
    }
    (start, end, body)
}

// ---- running ----

/// Slow reading on a thread of its own: extraction can take seconds and
/// waits on other threads, which the background executor's shouldn't.
fn off_thread(cx: &App, work: impl FnOnce() -> ToolResult + Send + 'static) -> Task<ToolResult> {
    let (sender, receiver) = futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new().name("reader-tool".into()).stack_size(16 * 1024 * 1024).spawn(move || {
        let _ = sender.send(work());
    });
    if let Err(error) = spawned {
        return Task::ready(ToolResult::failed(format!("The reader couldn't start: {error}")));
    }
    cx.background_spawn(async move { receiver.await.unwrap_or_else(|_| ToolResult::failed("The reader stopped before answering.")) })
}

fn answer(result: Result<String, String>) -> ToolResult {
    match result {
        Ok(text) => ToolResult::ok(text),
        Err(error) => ToolResult::failed(error),
    }
}

/// The chat's workspace, if a window shows one.
fn workspace(call: &Call, cx: &App) -> Option<Entity<PaneWorkspace>> {
    crate::workspace::for_chat(call.chat.as_deref(), cx).map(|(workspace, _)| workspace)
}

/// The open tab showing `path` as `kind`, preferring one on screen.
fn tab_showing(ws: &PaneWorkspace, kind: &str, path: &str, cx: &App) -> Option<TabInfo> {
    let tabs: Vec<TabInfo> = ws.tab_infos(cx).into_iter().filter(|tab| tab.kind == kind && tab.shows.as_deref() == Some(path)).collect();
    tabs.iter().find(|tab| tab.visible).or(tabs.first()).cloned()
}

// ---- PDFs ----

/// What is known of a PDF: from its open pane where it has them, the rest
/// from the file ([`PdfDoc::complete`]).
#[derive(Default)]
struct PdfDoc {
    pages: usize,
    /// The reader's page (or the tab's saved one), 1-based.
    page: Option<usize>,
    labels: Option<Vec<String>>,
    outline: Option<Arc<Vec<OutlineItem>>>,
    index: Option<TextIndex>,
}

fn pdf_live(call: &Call, path: &str, cx: &App) -> PdfDoc {
    let Some(workspace) = workspace(call, cx) else { return PdfDoc::default() };
    let ws = workspace.read(cx);
    let Some(tab) = tab_showing(ws, "pdf", path, cx) else { return PdfDoc::default() };
    match ws.pdf(&tab.id).map(|pdf| pdf.read(cx)).filter(|pdf| pdf.page_count() > 0) {
        Some(pdf) => PdfDoc {
            pages: pdf.page_count(),
            page: Some(pdf.page()),
            labels: pdf.labels().map(<[String]>::to_vec),
            outline: pdf.outline(),
            index: pdf.text_index(),
        },
        None => PdfDoc {
            page: ws.pane(&tab.id).and_then(|pane| pane.state.get("page")).and_then(Value::as_f64).map(|page| page.max(1.) as usize),
            ..PdfDoc::default()
        },
    }
}

/// Opens the PDF.js model on `bytes`: its pages and labels and, with
/// `outline`, the outline.
fn pdf_model(bytes: Arc<PdfBytes>, outline: bool) -> Result<(usize, Option<Vec<String>>, Option<Arc<Vec<OutlineItem>>>), String> {
    use futures::StreamExt as _;
    let (events, mut received) = futures::channel::mpsc::unbounded();
    let model = DocumentModel::open(bytes, events);
    let info = match futures::executor::block_on(received.next()) {
        Some(ModelEvent::Opened(Ok(info))) => info,
        Some(ModelEvent::Opened(Err(error))) if error.contains("assword") => {
            return Err("This PDF is password protected. Open an unlocked copy to read it here.".into());
        }
        Some(ModelEvent::Opened(Err(error))) => return Err(format!("This PDF can't be read: {error}")),
        _ => return Err("This PDF can't be read.".into()),
    };
    if !outline {
        return Ok((info.pages, info.labels, None));
    }
    model.request(Request::Outline, priority::VISIBLE);
    while let Some(event) = futures::executor::block_on(received.next()) {
        if let ModelEvent::Outline(items) = event {
            return Ok((info.pages, info.labels, items.ok()));
        }
    }
    Ok((info.pages, info.labels, None))
}

impl PdfDoc {
    /// Fills in from the file what the pane didn't have: the model's pages,
    /// labels and (with `outline`) outline, and (with `text`) a text index
    /// extracting from page `first` (1-based).
    fn complete(&mut self, vault: &Path, path: &str, outline: bool, text: bool, first: usize) -> Result<(), String> {
        let need_model = self.pages == 0 || (outline && self.outline.is_none());
        if !need_model && (!text || self.index.is_some()) {
            return Ok(());
        }
        let bytes = Arc::new(PdfBytes::load(&vault.join(path)).map_err(|_| format!("{path} could not be read."))?);
        if need_model {
            let (pages, labels, items) = pdf_model(bytes.clone(), outline)?;
            if self.pages == 0 {
                (self.pages, self.labels) = (pages, labels);
            }
            if self.outline.is_none() {
                self.outline = items;
            }
        }
        if text && self.index.is_none() && self.pages > 0 {
            let (events, _) = futures::channel::mpsc::unbounded();
            self.index = Some(TextIndex::start(bytes, self.pages, first.clamp(1, self.pages) - 1, events));
        }
        Ok(())
    }

    /// Page `page`'s text (1-based), waiting for its extraction until
    /// `deadline`.
    fn text(&self, page: usize, deadline: Instant) -> Option<String> {
        let reader = self.index.as_ref()?.reader();
        if !reader.wait(page - 1, &|| Instant::now() > deadline) {
            return None;
        }
        reader.page(page - 1).map(|text| page_text(text.items.iter().map(|item| (item.text.as_str(), item.has_eol))))
    }
}

fn read_pdf(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = match document_path(&call.vault, &call.args, Some(Kind::Pdf)) {
        Ok(path) => path,
        Err(error) => return ready(Err(error)),
    };
    let mut doc = pdf_live(&call, &path, cx);
    let requested = call.args.text("pages");
    off_thread(cx, move || {
        answer((|| {
            // The first page asked for, to start extraction there.
            let first =
                requested.as_deref().and_then(|pages| pages.trim().split(['-', '–']).next()?.trim().parse().ok()).or(doc.page).unwrap_or(1);
            doc.complete(&call.vault, &path, false, true, first)?;
            let current = doc.page.unwrap_or(1).clamp(1, doc.pages.max(1));
            let pages = page_range(requested.as_deref(), current, doc.pages)?;
            if let Some(index) = &doc.index {
                index.prioritize_pages(&pages.iter().map(|page| page - 1).collect::<Vec<_>>());
            }
            let deadline = Instant::now() + READ_WAIT;
            Ok(pdf_pages(&path, doc.pages, &pages, doc.labels.as_deref(), requested.is_none().then_some(current), |page| {
                doc.text(page, deadline)
            }))
        })())
    })
}

/// The outline as indented lines with page numbers, at most 200 entries.
fn outline_lines(items: &[OutlineItem], depth: usize, count: &mut usize, out: &mut Vec<String>) {
    for item in items {
        if *count >= 200 {
            return;
        }
        *count += 1;
        let page = item.dest.as_ref().map(|dest| format!(" — p. {}", dest.page)).unwrap_or_default();
        out.push(format!("{}- {}{page}", "  ".repeat(depth), item.title.trim()));
        outline_lines(&item.items, depth + 1, count, out);
    }
}

fn pdf_outline(vault: &Path, path: &str, mut doc: PdfDoc, live: bool) -> Result<String, String> {
    doc.complete(vault, path, true, false, 1)?;
    let mut lines = vec![
        format!("PDF {path}"),
        format!(
            "{} pages{}",
            doc.pages,
            doc.page.filter(|_| live).map(|page| format!("; the reader is on page {page}")).unwrap_or_default()
        ),
    ];
    match doc.outline.as_deref().filter(|items| !items.is_empty()) {
        Some(items) => {
            lines.extend(["".into(), "Outline (page numbers):".into()]);
            outline_lines(items, 0, &mut 0, &mut lines);
        }
        None => lines.push("This PDF has no outline; read pages directly or search it.".into()),
    }
    Ok(lines.join("\n"))
}

fn search_pdf(vault: &Path, path: &str, query: &str, mut doc: PdfDoc) -> Result<String, String> {
    doc.complete(vault, path, false, true, 1)?;
    if let Some(index) = &doc.index {
        index.prioritize(0);
    }
    let deadline = Instant::now() + SEARCH_WAIT;
    let mut results = Vec::new();
    let mut unread = None;
    for page in 1..=doc.pages {
        if results.len() >= MAX_MATCHES {
            break;
        }
        let Some(text) = doc.text(page, deadline) else {
            unread = Some(page);
            break;
        };
        let chars: Vec<char> = text.chars().collect();
        for at in find_all(&chars, query, MAX_MATCHES - results.len()) {
            results.push(format!("- p. {page}: {}", snippet(&chars, at, query.chars().count())));
        }
    }
    let partial = unread
        .map(|page| format!("\n[searched up to page {}; the rest of the text is still being extracted, so search again shortly]", page - 1))
        .unwrap_or_default();
    Ok(if results.is_empty() {
        format!("No matches for “{query}” in {path}. Scanned pages may have no text.{partial}")
    } else {
        format!(
            "{}{} matches for “{query}” in {path} (cite pages as [[{path}#page=N]]):\n{}{partial}",
            results.len(),
            if results.len() == MAX_MATCHES { "+" } else { "" },
            results.join("\n")
        )
    })
}

/// A page drawn `VIEW_SIZE` pixels on its long side, as a PNG: (PNG,
/// width, height).
fn render_page(bytes: Arc<PdfBytes>, page: usize) -> Result<(Vec<u8>, u32, u32, usize), String> {
    let document = engine::open(bytes).map_err(|error| match error {
        engine::OpenError::Password => "This PDF is password protected. Open an unlocked copy to read it here.".to_owned(),
        engine::OpenError::Invalid(message) => message,
    })?;
    let pages = document.page_count();
    if page > pages {
        return Err(format!("Pages run from 1 to {pages}."));
    }
    let b = document.page_box(page - 1);
    let (w, h) = b.size(0);
    let scale = VIEW_SIZE / w.max(h).max(1.);
    let (pw, ph) = render::page_pixels(&b, 0, scale);
    let mut pixels = vec![0u8; (pw * ph * 4) as usize];
    let (t, _, _) = engine::viewport(b.view, b.rotate, scale);
    document.render(page - 1, t, pw, ph, &mut pixels)?;
    // Drawn on white as BGRA; the picture needs RGB.
    let rgb: Vec<u8> = pixels.chunks_exact(4).flat_map(|px| [px[2], px[1], px[0]]).collect();
    let image = image::RgbImage::from_raw(pw, ph, rgb).ok_or("The page couldn't be drawn.")?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).map_err(|error| error.to_string())?;
    Ok((png.into_inner(), pw, ph, pages))
}

fn view_pdf_page(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = match document_path(&call.vault, &call.args, Some(Kind::Pdf)) {
        Ok(path) => path,
        Err(error) => return ready(Err(error)),
    };
    let page = match call.args.int("page", 1) {
        Ok(Some(page)) => page as usize,
        Ok(None) => return ready(Err("Give the `page` to see (1-based).".into())),
        Err(error) => return ready(Err(error)),
    };
    let mut doc = pdf_live(&call, &path, cx);
    let folder = match super::browser::picture::folder(&call, cx) {
        Ok(folder) => folder,
        Err(error) => return ready(Err(error)),
    };
    off_thread(cx, move || {
        let result = (|| -> Result<ToolResult, String> {
            let bytes = Arc::new(PdfBytes::load(&call.vault.join(&path)).map_err(|_| format!("{path} could not be read."))?);
            let (png, width, height, pages) = render_page(bytes, page)?;
            if doc.labels.is_none() && doc.pages == 0 {
                // The page's label, from the model, for a PDF that isn't open.
                doc.complete(&call.vault, &path, false, false, page).ok();
            }
            let label = doc
                .labels
                .as_deref()
                .and_then(|labels| labels.get(page - 1))
                .filter(|label| **label != page.to_string())
                .map(|label| format!(" (printed {label})"))
                .unwrap_or_default();
            let mut caption =
                format!("PDF {path}, page {page} of {pages}{label}, drawn {width} × {height} px — cite as [[{path}#page={page}]]");
            if let Some(folder) = &folder {
                let name = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".pdf");
                caption = format!("{caption}\n{}", super::browser::picture::save(folder, &png, &format!("{name} page {page}"))?);
            }
            use base64::Engine as _;
            Ok(ToolResult::ok(caption).with_image("image/png", base64::engine::general_purpose::STANDARD.encode(png)))
        })();
        result.unwrap_or_else(ToolResult::failed)
    })
}

// ---- books ----

/// A contents entry as `read_book` numbers it (`chaptersOf`).
#[derive(Clone, Debug, PartialEq)]
struct Chapter {
    number: usize,
    label: String,
    depth: usize,
    /// Its section, and the anchor it starts at.
    index: usize,
    hash: Option<String>,
}

fn section_of(package: &Package, spine: usize) -> Option<usize> {
    package.sections.iter().position(|section| section.spine_index == spine)
}

/// `chaptersOf`: the contents in reading order, else the linear sections.
fn chapters_of(package: &Package) -> Vec<Chapter> {
    fn visit(package: &Package, items: &[TocItem], depth: usize, chapters: &mut Vec<Chapter>) {
        for item in items {
            let target = item
                .href
                .as_deref()
                .and_then(|href| package.resolve_href(href))
                .and_then(|(spine, hash)| Some((section_of(package, spine)?, hash)));
            if let Some((index, hash)) = target
                && !chapters.iter().any(|chapter| chapter.index == index && chapter.hash == hash)
            {
                let label = item.label.trim();
                chapters.push(Chapter {
                    number: 0,
                    label: if label.is_empty() { "Untitled".into() } else { label.to_owned() },
                    depth,
                    index,
                    hash,
                });
            }
            visit(package, &item.subitems, depth + 1, chapters);
        }
    }
    let mut chapters = Vec::new();
    visit(package, &package.toc, 0, &mut chapters);
    if chapters.is_empty() {
        chapters = package
            .sections
            .iter()
            .enumerate()
            .filter(|(_, section)| section.linear.as_deref() != Some("no"))
            .map(|(index, _)| Chapter { number: 0, label: format!("Section {}", index + 1), depth: 0, index, hash: None })
            .collect();
    }
    chapters.sort_by_key(|chapter| chapter.index);
    for (number, chapter) in chapters.iter_mut().enumerate() {
        chapter.number = number + 1;
    }
    chapters
}

/// A book read from its file: sections parsed as they're needed.
struct Book {
    package: Package,
    files: Arc<dyn BookFiles>,
    fonts: epub_engine::plain::Fonts,
    sections: HashMap<usize, SectionText>,
    chapters: Vec<Chapter>,
}

impl Book {
    fn open(vault: &Path, path: &str) -> Result<Book, String> {
        let (package, files, _) = epub_engine::open(&vault.join(path)).map_err(|error| format!("This book can't be opened: {error}"))?;
        let chapters = chapters_of(&package);
        Ok(Book { package, files, fonts: epub_engine::book::system_fonts(), sections: HashMap::new(), chapters })
    }

    fn title(&self, path: &str) -> String {
        let title = self.package.title.trim();
        if title.is_empty() { file_stem(path) } else { title.to_owned() }
    }

    fn heading(&self, path: &str) -> String {
        let author = self.package.author.trim();
        format!("BOOK {path} — “{}”{}", self.title(path), if author.is_empty() { String::new() } else { format!(" by {author}") })
    }

    fn section(&mut self, index: usize) -> &SectionText {
        if !self.sections.contains_key(&index) {
            let href = self.package.sections.get(index).map(|section| section.href.clone()).unwrap_or_default();
            let source = self.files.read(&href).ok().flatten().unwrap_or_default();
            self.sections.insert(index, SectionText::parse(&href, &source, &self.fonts));
        }
        &self.sections[&index]
    }

    fn linear(&self, index: usize) -> bool {
        self.package.sections.get(index).is_some_and(|section| section.linear.as_deref() != Some("no"))
    }

    /// `chapterStart`: where a chapter begins in its section's text.
    fn chapter_start(&mut self, number: usize) -> usize {
        let chapter = self.chapters[number - 1].clone();
        chapter.hash.as_deref().and_then(|hash| self.section(chapter.index).id_offset(hash)).unwrap_or(0)
    }

    /// `chapterText`: from its anchor to the next chapter's.
    fn chapter_text(&mut self, number: usize) -> String {
        let chapter = self.chapters[number - 1].clone();
        let next = self.chapters.get(number).cloned();
        let start = self.chapter_start(number);
        let last = match &next {
            Some(next) if next.index > chapter.index => next.index - 1,
            Some(_) => chapter.index,
            None => self.package.sections.len().saturating_sub(1),
        };
        let mut parts = Vec::new();
        for index in chapter.index..=last {
            if !self.linear(index) && index != chapter.index {
                continue;
            }
            let end = match &next {
                Some(next) if next.index == index => Some(self.chapter_start(next.number)),
                _ => None,
            };
            let text = &self.section(index).text;
            let chars: Vec<char> = text.chars().collect();
            let from = if index == chapter.index { start } else { 0 };
            let to = end.unwrap_or(chars.len()).min(chars.len());
            parts.push(chars[from.min(to)..to].iter().collect::<String>());
        }
        let mut lines: Vec<&str> = Vec::new();
        let joined = parts.join("\n\n");
        for line in joined.split('\n') {
            // Three or more line breaks become two.
            if !(line.is_empty() && lines.len() >= 2 && lines[lines.len() - 1].is_empty()) {
                lines.push(line);
            }
        }
        lines.join("\n").trim().to_owned()
    }

    /// A CFI's section and offset in that section's text.
    fn locate(&mut self, cfi: &str) -> Option<(usize, usize)> {
        let (spine, local) = self.package.resolve_cfi(cfi)?;
        let section = section_of(&self.package, spine)?;
        let offset = self.section(section).cfi_offset(&local).unwrap_or(0);
        Some((section, offset))
    }

    /// `bookPosition`: the chapter a CFI is in, and its offset in that
    /// chapter's text.
    fn position(&mut self, cfi: &str) -> Option<(usize, usize)> {
        let (section, offset) = self.locate(cfi)?;
        let candidates: Vec<Chapter> = self.chapters.iter().filter(|chapter| chapter.index <= section).cloned().collect();
        let mut chapter = candidates.last()?.clone();
        // Within one section, the last chapter anchor before the position.
        for candidate in candidates.iter().rev() {
            if candidate.index < section || self.chapter_start(candidate.number) <= offset {
                chapter = candidate.clone();
                break;
            }
        }
        let mut within = offset as i64 - if chapter.index == section { self.chapter_start(chapter.number) as i64 } else { 0 };
        for index in chapter.index..section {
            within += self.section(index).text.chars().count() as i64 + 2;
        }
        Some((chapter.number, within.max(0) as usize))
    }

    /// The text between two CFIs (a spread's start and end).
    fn between(&mut self, start: &str, end: &str) -> Option<String> {
        let (section, from) = self.locate(start)?;
        let to = self.locate(end).filter(|(s, _)| *s == section).map(|(_, to)| to);
        let chars: Vec<char> = self.section(section).text.chars().collect();
        let to = to.unwrap_or(chars.len()).min(chars.len());
        Some(chars[from.min(to)..to].iter().collect())
    }
}

/// A book chip's place, read from the file (off the UI thread): the
/// chapter number read_book takes, the chapter count, the character offset
/// in the chapter, and the text from `start` to `end` (the page on screen).
pub(crate) fn book_place(vault: &Path, path: &str, cfi: &str, start: &str, end: &str) -> Option<(usize, usize, usize, String)> {
    let mut book = Book::open(vault, path).ok()?;
    let (number, offset) = book.position(cfi)?;
    let text = book.between(start, end).unwrap_or_default();
    Some((number, book.chapters.len(), offset, text))
}

/// Where a book's reader is.
#[derive(Clone, Debug)]
struct BookPosition {
    cfi: String,
    fraction: f64,
    chapter: String,
    /// The shown spread's start and end, and its page in the chapter (an
    /// open reader only).
    shown: Option<(String, String, usize, usize)>,
}

/// The open reader's position, else the saved one.
fn book_position(call: &Call, path: &str, cx: &App) -> Option<BookPosition> {
    let live = workspace(call, cx).and_then(|workspace| {
        let ws = workspace.read(cx);
        let tab = tab_showing(ws, "epub", path, cx)?;
        let info = ws.epub(&tab.id)?.read(cx).current()?.info.clone();
        Some(BookPosition {
            cfi: info.cfi,
            fraction: info.fraction,
            chapter: info.chapter,
            shown: Some((info.start, info.end, info.page, info.pages)),
        })
    });
    live.or_else(|| {
        crate::epub::saved_position(&call.vault, path).map(|saved| BookPosition {
            cfi: saved.cfi,
            fraction: saved.fraction,
            chapter: saved.chapter,
            shown: None,
        })
    })
}

fn percent(fraction: f64) -> i64 {
    (fraction * 100.).round() as i64
}

fn book_outline(book: &mut Book, path: &str, position: Option<BookPosition>) -> String {
    let at = position.as_ref().and_then(|position| book.position(&position.cfi));
    let mut lines = vec![book.heading(path)];
    lines.push(match &position {
        Some(position) => format!(
            "The reader is {}, {}% through the book.",
            at.map(|(chapter, _)| format!("in chapter {chapter}")).unwrap_or_else(|| "at an unknown chapter".into()),
            percent(position.fraction)
        ),
        None => "Not started yet.".into(),
    });
    lines.extend(["".into(), "Chapters (use these numbers with read_book):".into()]);
    for chapter in book.chapters.iter().take(300) {
        let here = if at.is_some_and(|(number, _)| number == chapter.number) { "  ← reader is here" } else { "" };
        lines.push(format!("{}{}. {}{here}", "  ".repeat(chapter.depth.min(4)), chapter.number, chapter.label));
    }
    if book.chapters.len() > 300 {
        lines.push(format!("… and {} more", book.chapters.len() - 300));
    }
    lines.join("\n")
}

fn read_book(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = match document_path(&call.vault, &call.args, Some(Kind::Epub)) {
        Ok(path) => path,
        Err(error) => return ready(Err(error)),
    };
    let (number, offset) = match (call.args.int("chapter", 1), call.args.int("offset", 0)) {
        (Ok(number), Ok(offset)) => (number.map(|n| n as usize), offset.map(|n| n as usize)),
        (Err(error), _) | (_, Err(error)) => return ready(Err(error)),
    };
    let position = if number.is_none() { book_position(&call, &path, cx) } else { None };
    off_thread(cx, move || {
        answer((|| {
            let mut book = Book::open(&call.vault, &path)?;
            let count = book.chapters.len();
            if count == 0 {
                return Err("This book has no readable chapters.".into());
            }
            if number.is_some_and(|n| n > count) {
                return Err(format!("Chapters run from 1 to {count}; see document_outline."));
            }
            let (mut chapter, mut marker) = (number.unwrap_or(1), None);
            if let Some((at, within)) = position.as_ref().and_then(|position| book.position(&position.cfi)) {
                (chapter, marker) = (at, Some(within));
            }
            let text = book.chapter_text(chapter);
            let length = text.chars().count();
            let (start, end, body) = book_part(&text, offset, marker);
            let label = book.chapters[chapter - 1].label.clone();
            let whereabouts = match (&position, marker) {
                (Some(position), Some(_)) => format!(" (where the reader is, {}% through)", percent(position.fraction)),
                _ => String::new(),
            };
            let header = format!(
                "BOOK {path} — “{}”, chapter {chapter} of {count}: {label}{whereabouts}. Characters {start}–{end} of {length}.",
                book.title(&path)
            );
            let citation = match (&position, marker) {
                (Some(position), Some(_)) => format!("\nCite the reader's passage as {}.", book_citation(&path, &position.cfi, &label)),
                _ => String::new(),
            };
            let more = if end < length {
                format!("\n[continue with chapter={chapter}, offset={end}]")
            } else if chapter < count {
                format!("\n[end of chapter; next is chapter {}: {}]", chapter + 1, book.chapters[chapter].label)
            } else {
                "\n[end of book]".into()
            };
            Ok(format!("{header}{citation}\n\n{body}{more}"))
        })())
    })
}

fn search_book(vault: &Path, path: &str, query: &str) -> Result<String, String> {
    let mut book = Book::open(vault, path)?;
    let mut results = Vec::new();
    for index in 0..book.package.sections.len() {
        if results.len() >= MAX_MATCHES {
            break;
        }
        if !book.linear(index) {
            continue;
        }
        let chars: Vec<char> = book.section(index).text.chars().collect();
        let chapter = book
            .chapters
            .iter()
            .filter(|chapter| chapter.index <= index)
            .last()
            .map(|chapter| (chapter.number.to_string(), format!(" ({})", chapter.label)));
        let (number, label) = chapter.unwrap_or_else(|| ("?".into(), String::new()));
        for at in find_all(&chars, query, MAX_MATCHES - results.len()) {
            results.push(format!("- chapter {number}{label}: {}", snippet(&chars, at, query.chars().count())));
        }
    }
    Ok(if results.is_empty() {
        format!("No matches for “{query}” in {path}.")
    } else {
        format!(
            "{}{} matches for “{query}” in {path}; read around them with read_book:\n{}",
            results.len(),
            if results.len() == MAX_MATCHES { "+" } else { "" },
            results.join("\n")
        )
    })
}

// ---- the other tools ----

fn document_outline(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = match document_path(&call.vault, &call.args, None) {
        Ok(path) => path,
        Err(error) => return ready(Err(error)),
    };
    if kind_of(&path) == Some(Kind::Pdf) {
        let doc = pdf_live(&call, &path, cx);
        let live = doc.pages > 0;
        return off_thread(cx, move || answer(pdf_outline(&call.vault, &path, doc, live)));
    }
    let position = book_position(&call, &path, cx);
    off_thread(cx, move || answer(Book::open(&call.vault, &path).map(|mut book| book_outline(&mut book, &path, position))))
}

fn search_document(call: Call, cx: &mut App) -> Task<ToolResult> {
    let path = match document_path(&call.vault, &call.args, None) {
        Ok(path) => path,
        Err(error) => return ready(Err(error)),
    };
    let Some(query) = call.args.text("query") else { return ready(Err("Give a `query` to search for.".into())) };
    if kind_of(&path) == Some(Kind::Pdf) {
        let doc = pdf_live(&call, &path, cx);
        return off_thread(cx, move || answer(search_pdf(&call.vault, &path, &query, doc)));
    }
    off_thread(cx, move || answer(search_book(&call.vault, &path, &query)))
}

/// An open note, PDF or book as `reader_state` describes it, read on the
/// UI thread; `detail` adds the visible text.
enum Entry {
    Note {
        path: String,
        visible: bool,
        unsaved: bool,
        selected: Option<(String, usize, usize)>,
    },
    Pdf {
        path: String,
        visible: bool,
        detail: bool,
        doc: PdfDoc,
        view: Option<(f64, String, u16)>,
        selected: String,
    },
    Book {
        path: String,
        visible: bool,
        detail: bool,
        title: Option<(String, Option<String>)>,
        position: Option<BookPosition>,
        selected: String,
    },
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

fn entries(call: &Call, only: Option<&str>, cx: &App) -> Option<Vec<Entry>> {
    let workspace = workspace(call, cx)?;
    let ws = workspace.read(cx);
    let mut tabs: Vec<TabInfo> = ws
        .tab_infos(cx)
        .into_iter()
        .filter(|tab| {
            matches!(tab.kind.as_str(), "note" | "pdf" | "epub")
                && tab.shows.as_deref().is_some_and(|path| only.is_none_or(|only| only == path))
        })
        .collect();
    tabs.sort_by_key(|tab| (!tab.visible, !tab.focused));
    tabs.truncate(if only.is_some() { 4 } else { 12 });
    let entries = tabs
        .into_iter()
        .map(|tab| {
            let path = tab.shows.clone().unwrap_or_default();
            let (visible, detail) = (tab.visible, tab.visible || only.is_some());
            match tab.kind.as_str() {
                "note" => {
                    let note = ws.note(&tab.id).map(|note| note.read(cx));
                    let selected = note.and_then(|note| note.chat_selection(cx)).map(|(text, from, to)| {
                        (text.get(from..to).unwrap_or("").to_owned(), line_of(&text, from), line_of(&text, to.saturating_sub(1).max(from)))
                    });
                    Entry::Note { path, visible, unsaved: tab.unsaved, selected }
                }
                "pdf" => {
                    let pdf = ws.pdf(&tab.id).map(|pdf| pdf.read(cx)).filter(|pdf| pdf.page_count() > 0);
                    let view = pdf.map(|pdf| (pdf.scale(), pdf.zoom_value().to_owned(), pdf.rotation()));
                    let selected = pdf.map(|pdf| pdf.selected_text()).unwrap_or_default();
                    let doc = pdf_live(call, &path, cx);
                    Entry::Pdf { path, visible, detail, doc, view, selected }
                }
                _ => {
                    let epub = ws.epub(&tab.id).map(|epub| epub.read(cx));
                    let title =
                        epub.filter(|epub| epub.is_ready()).map(|epub| (epub.title().to_string(), epub.author().map(str::to_owned)));
                    let selected = epub
                        .and_then(|epub| epub.selection())
                        .filter(|selection| !selection.dragging)
                        .map(|selection| selection.text.clone())
                        .unwrap_or_default();
                    let position = book_position(call, &path, cx);
                    Entry::Book { path, visible, detail, title, position, selected }
                }
            }
        })
        .collect();
    Some(entries)
}

/// `readerState`'s text, from what the UI thread read.
fn describe(vault: &Path, entries: Vec<Entry>) -> String {
    let deadline = Instant::now() + Duration::from_secs(2);
    let on_screen = |visible: bool| if visible { " [on screen]" } else { "" };
    let mut out = Vec::new();
    for entry in entries {
        let mut lines = Vec::new();
        match entry {
            Entry::Note { path, visible, unsaved, selected } => {
                lines.push(format!("NOTE {path}{}{}", on_screen(visible), if unsaved { " (edits being saved)" } else { "" }));
                if let Some((text, from, to)) = selected {
                    lines.push(format!("  selected (lines {from}–{to}): “{}”", quote(&text, 1200)));
                }
            }
            Entry::Pdf { path, visible, detail, doc, view, selected } => {
                let page = doc.page.unwrap_or(1);
                let label = doc.labels.as_deref().and_then(|labels| labels.get(page - 1)).cloned();
                let printed = label
                    .as_ref()
                    .filter(|label| **label != page.to_string())
                    .map(|label| format!(" (printed page {label})"))
                    .unwrap_or_default();
                let of = if doc.pages > 0 { format!(" of {}", doc.pages) } else { String::new() };
                let state = match &view {
                    Some((scale, zoom, rotation)) => format!(
                        ", zoom {}{}",
                        if *scale > 0. { format!("{}%", (scale * 100.).round()) } else { zoom.clone() },
                        if *rotation > 0 { format!(", rotated {rotation}°") } else { String::new() }
                    ),
                    None => ", not loaded yet".into(),
                };
                lines.push(format!("PDF {path}{}", on_screen(visible)));
                lines.push(format!("  page {page}{of}{printed}{state}"));
                lines.push(format!(
                    "  cite as {}",
                    pdf_citation(&path, page as i64, &format!("{}, page {}", file_stem(&path), label.unwrap_or_else(|| page.to_string())))
                ));
                if !selected.trim().is_empty() {
                    lines.push(format!("  selected: “{}”", quote(&selected, 1200)));
                }
                if detail && let Some(text) = doc.text(page, deadline).filter(|text| !text.is_empty()) {
                    lines.push(format!("  page {page} text: “{}”", quote(&text, if visible { 1500 } else { 700 })));
                }
            }
            Entry::Book { path, visible, detail, title, position, selected } => {
                let by = match &title {
                    Some((title, author)) => {
                        format!(" — “{title}”{}", author.as_ref().map(|author| format!(" by {author}")).unwrap_or_default())
                    }
                    None => String::new(),
                };
                lines.push(format!("BOOK {path}{by}{}", on_screen(visible)));
                match &position {
                    Some(position) => {
                        let at = if position.chapter.is_empty() {
                            "an untitled section".to_owned()
                        } else {
                            format!("chapter “{}”", position.chapter)
                        };
                        let page = position
                            .shown
                            .as_ref()
                            .filter(|shown| shown.3 > 0)
                            .map(|shown| format!(", page {} of {} in this chapter", shown.2, shown.3))
                            .unwrap_or_default();
                        lines.push(format!("  at {at}{page}, {}% through the book", percent(position.fraction)));
                        let label = if !position.chapter.is_empty() {
                            position.chapter.clone()
                        } else {
                            title.as_ref().map(|t| t.0.clone()).unwrap_or_else(|| "passage".into())
                        };
                        lines.push(format!("  cite as {}", book_citation(&path, &position.cfi, &label)));
                    }
                    None => lines.push("  not started".into()),
                }
                if !selected.trim().is_empty() {
                    lines.push(format!("  selected: “{}”", quote(&selected, 1200)));
                }
                let shown = position.as_ref().and_then(|position| position.shown.clone()).filter(|_| detail);
                if let Some((start, end, _, _)) = shown
                    && let Some(text) =
                        Book::open(vault, &path).ok().and_then(|mut book| book.between(&start, &end)).filter(|text| !text.trim().is_empty())
                {
                    lines.push(format!("  visible text: “{}”", quote(&text, if visible { 1800 } else { 800 })));
                }
            }
        }
        out.push(lines.join("\n"));
    }
    format!("{}\n\nRead further with read_pdf / read_book; list chapters or the outline with document_outline.", out.join("\n\n"))
}

fn reader_state(call: Call, cx: &mut App) -> Task<ToolResult> {
    let only = match call.args.text("path") {
        Some(_) => match document_path(&call.vault, &call.args, None) {
            Ok(path) => Some(path),
            Err(error) => return ready(Err(error)),
        },
        None => None,
    };
    let Some(entries) = entries(&call, only.as_deref(), cx) else { return ready(Err("No workspace is open.".into())) };
    if entries.is_empty() {
        return ready(Ok(match only {
            Some(only) => format!("{only} is not open. Use document_outline, read_pdf or read_book to read it anyway."),
            None => "No notes, PDFs or books are open.".into(),
        }));
    }
    off_thread(cx, move || ToolResult::ok(describe(&call.vault, entries)))
}

// ---- the catalogue ----

fn path() -> Value {
    string("Vault-relative path of the PDF or EPUB, e.g. \"Books/Deep Work.epub\".")
}

fn verb(running: bool, past: &str, present: &str) -> String {
    if running { present.to_owned() } else { past.to_owned() }
}

/// A document's name for the titles: its file name without `.pdf`/`.epub`.
fn file(args: &Args) -> String {
    args.text("path").map(|path| file_stem(&path)).unwrap_or_else(|| "document".into())
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "reader_state",
            category: Category::Readers,
            effect: Effect::Reads,
            description: "Describe the open notes, PDFs and books: which are on screen, the current page or chapter, reading progress, any selected text, and an excerpt of the visible page. Call this when the user refers to \"this page\", \"here\" or what they are reading.",
            schema: || (json!({ "path": string("Optionally limit to one open document.") }), &[]),
            title: |_, running| verb(running, "Checked what’s open", "Checking what’s open"),
            run: reader_state,
        },
        Tool {
            name: "document_outline",
            category: Category::Readers,
            effect: Effect::Reads,
            description: "List a PDF's outline (with page numbers) or an EPUB book's table of contents (numbered chapters), with title, author, length and where the reader currently is.",
            schema: || (json!({ "path": path() }), &["path"]),
            title: |args, running| format!("{} the contents of {}", verb(running, "Looked at", "Looking at"), file(args)),
            run: document_outline,
        },
        Tool {
            name: "read_pdf",
            category: Category::Readers,
            effect: Effect::Reads,
            description: "Read the text of PDF pages. Without `pages`, reads the page open in the reader (or where the user last was). At most 10 pages per call.",
            schema: || (json!({ "path": path(), "pages": string("Page number or range, e.g. \"12\" or \"12-14\".") }), &["path"]),
            title: |args, running| {
                let pages =
                    args.text("pages").map(|p| format!(", {} {p}", if p.contains('-') { "pages" } else { "page" })).unwrap_or_default();
                format!("{} {}{pages}", verb(running, "Read", "Reading"), file(args))
            },
            run: read_pdf,
        },
        Tool {
            name: "read_book",
            category: Category::Readers,
            effect: Effect::Reads,
            description: "Read text from an EPUB book. Without `chapter`, returns the passage around the reader's current position, marking where the reader is. With `chapter` (a number from document_outline), returns that chapter. Long text is returned in parts; pass the reported `offset` to continue.",
            schema: || {
                (
                    json!({ "path": path(), "chapter": integer("Chapter number from document_outline.", 1), "offset": integer("Character offset within the chapter to continue from.", 0) }),
                    &["path"],
                )
            },
            title: |args, running| {
                let chapter = args.get("chapter").and_then(Value::as_i64).map(|c| format!(", chapter {c}")).unwrap_or_default();
                format!("{} {}{chapter}", verb(running, "Read", "Reading"), file(args))
            },
            run: read_book,
        },
        Tool {
            name: "search_document",
            category: Category::Readers,
            effect: Effect::Reads,
            description: "Find text in a PDF or EPUB book. Returns matching pages or chapters with short snippets.",
            schema: || (json!({ "path": path(), "query": string("Words or phrase to find (case-insensitive).") }), &["path", "query"]),
            title: |args, running| {
                let query = args.text("query").map(|q| format!(" for “{q}”")).unwrap_or_default();
                format!("{} {}{query}", verb(running, "Searched", "Searching"), file(args))
            },
            run: search_document,
        },
        Tool {
            name: "view_pdf_page",
            category: Category::Readers,
            effect: Effect::Reads,
            description: "See a PDF page as an image (about 1,200 pixels on its long side), for what its text misses: figures, charts, tables, equations, scans and layout. Answers with the picture and a caption naming the page. `save` keeps the picture with the chat and gives the Markdown that shows it in your reply.",
            schema: || {
                (
                    json!({ "path": path(), "page": integer("Page number, from 1.", 1), "save": boolean("Also keep the picture with this chat, to show the user in your reply (the answer gives the Markdown).") }),
                    &["path", "page"],
                )
            },
            title: |args, running| {
                let page = args.get("page").and_then(Value::as_i64).map(|p| format!("page {p} of ")).unwrap_or_default();
                format!("{} {page}{}", verb(running, "Looked at", "Looking at"), file(args))
            },
            run: view_pdf_page,
        },
    ]
}

#[cfg(test)]
mod tests {
    // Named, not `super::*`: gpui's `test` attribute would shadow the built-in one.
    use super::{
        Args, Book, BookPosition, MARKER, book_outline, book_part, clip, decode_uri, file_stem, find_all, page_range, page_text, pdf_pages,
        quote, search_book, snippet,
    };
    use serde_json::{Value, json};

    #[test]
    fn titles_follow_electrons_wording() {
        let title = |name: &str, args: Value, running: bool| (super::super::find(name).unwrap().title)(&Args::from_value(&args), running);
        assert_eq!(title("read_pdf", json!({ "path": "Papers/A.pdf", "pages": "3-4" }), false), "Read A, pages 3-4");
        assert_eq!(title("read_pdf", json!({ "path": "Papers/A.pdf", "pages": "3" }), true), "Reading A, page 3");
        assert_eq!(title("read_book", json!({ "path": "Books/B.epub", "chapter": 2 }), false), "Read B, chapter 2");
        assert_eq!(title("search_document", json!({ "path": "B.epub", "query": "tide" }), false), "Searched B for “tide”");
        assert_eq!(title("document_outline", json!({}), true), "Looking at the contents of document");
        assert_eq!(title("reader_state", json!({}), false), "Checked what’s open");
        assert_eq!(title("view_pdf_page", json!({ "path": "A.pdf", "page": 4 }), false), "Looked at page 4 of A");
    }

    #[test]
    fn page_ranges_are_bounded() {
        assert_eq!(page_range(None, 7, 20), Ok(vec![7]));
        assert_eq!(page_range(Some("12"), 1, 20), Ok(vec![12]));
        assert_eq!(page_range(Some(" 3 - 5 "), 1, 20), Ok(vec![3, 4, 5]));
        assert_eq!(page_range(Some("3–5"), 1, 20), Ok(vec![3, 4, 5]));
        assert_eq!(page_range(Some("1-50"), 1, 20), Ok((1..=10).collect()));
        assert_eq!(page_range(Some("18-30"), 1, 20), Ok(vec![18, 19, 20]));
        assert_eq!(page_range(Some("21"), 1, 20), Err("Pages run from 1 to 20.".into()));
        assert_eq!(page_range(Some("5-3"), 1, 20), Err("Pages run from 1 to 20.".into()));
        assert!(page_range(Some("two"), 1, 20).unwrap_err().starts_with("Give pages"));
    }

    #[test]
    fn read_pdf_keeps_to_its_budget() {
        let page = "word ".repeat(1000);
        let pages: Vec<usize> = (1..=10).collect();
        let mut asked = Vec::new();
        let text = pdf_pages("A.pdf", 40, &pages, None, None, |n| {
            asked.push(n);
            Some(page.trim().to_owned())
        });
        // 24,000 characters: four whole pages and the fifth cut.
        assert_eq!(asked, [1, 2, 3, 4, 5]);
        assert!(text.contains("--- page 5 — cite as [[A.pdf#page=5]] ---"), "{text}");
        assert!(text.contains("[stopped after page 5 to keep this short; continue with pages \"6-10\"]"), "{text}");
        let labels = vec!["i".to_owned(), "2".to_owned()];
        let short = pdf_pages("A.pdf", 2, &[1, 2], Some(&labels), Some(1), |n| (n == 1).then(|| "Text".to_owned()).or(Some(String::new())));
        assert!(short.starts_with("PDF A.pdf, 2 pages — the page open in the reader (1).\n--- page 1 (printed i) — cite as [[A.pdf#page=1]] ---\nText\n--- page 2 — cite"), "{short}");
        assert!(short.contains("(no selectable text on this page"), "{short}");
        let ten = pdf_pages("A.pdf", 40, &pages, None, None, |_| Some("x".into()));
        assert!(ten.ends_with("[read up to 10 pages per call]"), "{ten}");
    }

    #[test]
    fn book_parts_continue_and_mark_the_reader() {
        let text = "a".repeat(30_000);
        let (start, end, body) = book_part(&text, None, None);
        assert_eq!((start, end, body.chars().count()), (0, 12_000, 12_000));
        let (start, end, _) = book_part(&text, Some(24_000), None);
        assert_eq!((start, end), (24_000, 30_000));
        let (start, end, body) = book_part(&text, None, Some(5_000));
        assert_eq!((start, end), (3_000, 15_000));
        assert_eq!(body.find(MARKER).map(|at| body[..at].chars().count()), Some(2_000));
        let (_, _, body) = book_part("short", Some(99), Some(2));
        assert_eq!(body, "");
    }

    #[test]
    fn text_helpers_match_electrons() {
        assert_eq!(
            page_text([("Title", false), ("", true), ("One  ", true), ("", true), ("", true), ("", true), ("Two", false)]),
            "Title\nOne\n\nTwo"
        );
        let chars: Vec<char> = "Ab ab AB".chars().collect();
        assert_eq!(find_all(&chars, "ab", 30), [0, 3, 6]);
        assert_eq!(find_all(&chars, "ab", 2), [0, 3]);
        assert_eq!(find_all(&chars, "  ", 2), Vec::<usize>::new());
        let long: Vec<char> = format!("{}needle{}", "x ".repeat(100), " y".repeat(100)).chars().collect();
        let at = find_all(&long, "NEEDLE", 1)[0];
        let cut = snippet(&long, at, 6);
        assert!(cut.starts_with('…') && cut.ends_with('…') && cut.contains("needle"), "{cut}");
        assert_eq!(quote("  a\n b  ", 10), "a b");
        assert_eq!(clip("abcdef", 3), "abc…");
        assert_eq!(decode_uri("Books/Deep%20Work.epub"), "Books/Deep Work.epub");
        assert_eq!(file_stem("Papers/A.pdf"), "A");
    }

    /// The fixture book's chapters, their text and a position's offset.
    #[test]
    fn books_read_by_chapter() {
        let dir = std::env::temp_dir().join(format!("notolibra-readers-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        epub_engine::fixture::write(&dir.join("Attention.epub")).unwrap();
        let mut book = Book::open(&dir, "Attention.epub").unwrap();
        let labels: Vec<&str> = book.chapters.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Beginning with attention", "The shape of a question", "Keeping a reading practice"]);
        let two = book.chapter_text(2);
        assert!(two.starts_with("The shape of a question\n\nChapter 2 begins here.\n\nReading is a conversation"), "{}", &two[..200]);
        assert!(two.contains("Cell oneCell two\n\n- First item\n- Second item"), "{two}");
        assert!(!two.contains("__epubExecuted"), "scripts are left out");
        // The second section's second element (`<p id="start">`).
        let section = &book.package.sections[1].cfi.clone();
        let cfi = format!("epubcfi({}!/4/4/1:8)", section.trim_start_matches("epubcfi(").trim_end_matches(')'));
        let (chapter, offset) = book.position(&cfi).unwrap();
        assert_eq!(chapter, 2);
        assert_eq!(&two[offset..offset + 5], "2 beg");
        let outline =
            book_outline(&mut book, "Attention.epub", Some(BookPosition { cfi, fraction: 0.4, chapter: String::new(), shown: None }));
        assert!(
            outline.contains("The reader is in chapter 2, 40% through the book.")
                && outline.contains("2. The shape of a question  ← reader is here"),
            "{outline}"
        );
        let found = search_book(&dir, "Attention.epub", "BEGINS HERE").unwrap();
        assert!(
            found.starts_with("3 matches for “BEGINS HERE” in Attention.epub")
                && found.contains("- chapter 3 (Keeping a reading practice): Keeping a reading practice Chapter 3 begins here."),
            "{found}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
