//! What the Chat applet asks of the workspace for context (docs/native-chat.md,
//! M3; Electron's `src/chat/capture.ts` and `bridge.ts`):
//!
//! - **`@` candidates:** web pages open in browser tabs (those on screen
//!   first), open terminals, then the files open in tabs.
//! - **Capture at send:** live references read the open view's current text
//!   (unsaved edits included) or the file, a reader's location, a
//!   terminal's recent output.
//! - **⌘L (`AddToChat`):** the active pane's selection, or the document
//!   itself, goes to a chat as chips — from notes, PDFs, books, code,
//!   terminals and web pages (and Ask chat in Tasks and Calendar). A chat
//!   pane on screen keeps its chat (the one used last, if it's on screen);
//!   otherwise the chips start a new chat in the chat pane, brought up or
//!   opened beside the documents.
//! - **Tutor mode** (`ToggleTutorMode`, docs/learn.md → Tutor mode): every
//!   Add to chat goes to a lesson's tutor instead, as Learn's Add to Tutor
//!   does: the lesson a Tutor pane shows, else the one Learn used last.

use super::{PaneContent, PaneWorkspace};
use crate::chat::records;
use chat_model::ContextRecord;
use gpui_kit::*;
use serde_json::{Map, Value};

pub use crate::chat::workspace_api::{CurrentTab, MentionSources, WebPageSource};

/// The name a PDF area's picture takes in chat (the area's record names it).
const AREA_PICTURE: &str = "Marked area.png";

/// Where Add to chat's chips went: a chat, or a lesson's tutor (tutor mode).
pub enum ChatTarget {
    Chat(Entity<crate::chat::ChatPane>),
    Tutor(Entity<crate::learn::TutorPane>),
}

impl ChatTarget {
    /// Pictures beside the chips, in the same composer.
    pub fn add_images(&self, images: Vec<(String, Vec<u8>)>, cx: &mut App) {
        match self {
            ChatTarget::Chat(chat) => chat.update(cx, |chat, cx| chat.add_images(images, cx)),
            ChatTarget::Tutor(tutor) => tutor.update(cx, |tutor, cx| tutor.add_images(images, cx)),
        }
    }

    fn downgrade(&self) -> WeakChatTarget {
        match self {
            ChatTarget::Chat(chat) => WeakChatTarget::Chat(chat.downgrade()),
            ChatTarget::Tutor(tutor) => WeakChatTarget::Tutor(tutor.downgrade()),
        }
    }
}

enum WeakChatTarget {
    Chat(WeakEntity<crate::chat::ChatPane>),
    Tutor(WeakEntity<crate::learn::TutorPane>),
}

impl WeakChatTarget {
    fn upgrade(&self) -> Option<ChatTarget> {
        match self {
            WeakChatTarget::Chat(chat) => chat.upgrade().map(ChatTarget::Chat),
            WeakChatTarget::Tutor(tutor) => tutor.upgrade().map(ChatTarget::Tutor),
        }
    }
}

impl PaneWorkspace {
    /// Open web pages, terminals and files, for the composer's `@` menu.
    pub fn chat_mention_sources(&self, cx: &App) -> MentionSources {
        let mut sources = MentionSources::default();
        let visible: Vec<String> = self.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).collect();
        // Most recently viewed first.
        let mut panes = self.ordered_panes();
        panes.sort_by_key(|id| std::cmp::Reverse(self.recency.rank(id)));
        let mut current: Option<((bool, u64), CurrentTab)> = None;
        for id in panes {
            let Some(pane) = self.pane(&id) else { continue };
            let tab = match pane.kind.as_str() {
                "browser" => match self.web_page_of(&id, cx) {
                    Some((url, title)) => {
                        sources.pages.push(WebPageSource { visible: visible.contains(&id), tab: id.clone(), title, url });
                        CurrentTab::Page(id.clone())
                    }
                    None => continue,
                },
                "terminal" => {
                    let (Some(terminal), title) = (
                        pane.state.get("terminalId").and_then(Value::as_str),
                        pane.state.get("label").and_then(Value::as_str).unwrap_or("Terminal"),
                    ) else {
                        continue;
                    };
                    sources.terminals.push((terminal.to_owned(), title.to_owned()));
                    CurrentTab::Terminal(terminal.to_owned())
                }
                "note" | "pdf" | "epub" | "code" => {
                    let Some(path) = pane.resource.as_ref().filter(|p| records::mentionable(p)) else { continue };
                    if !sources.open.contains(path) {
                        sources.open.push(path.clone());
                        if let Some((_, info)) = self.book_place(path, cx) {
                            sources.places.push((path.clone(), records::book_place_label(&info)));
                        }
                    }
                    CurrentTab::File(path.clone())
                }
                _ => continue,
            };
            let rank = (visible.contains(&id), self.recency.rank(&id));
            if current.as_ref().is_none_or(|(best, _)| rank > *best) {
                current = Some((rank, tab));
            }
        }
        sources.pages.sort_by_key(|page| !page.visible);
        sources.current = current.map(|(_, tab)| tab);
        sources
    }

    /// An open book's title and where its reader is.
    pub fn book_place(&self, path: &str, cx: &App) -> Option<(String, epub_engine::book::SpreadInfo)> {
        let Some(PaneContent::Epub(epub)) = self.pane_showing("epub", path) else { return None };
        let epub = epub.read(cx);
        Some((epub.title().to_string(), epub.current()?.info.clone()))
    }

    /// The web page a browser tab shows: (address, title); None for a new
    /// tab or a page that isn't on the web.
    pub fn web_page_of(&self, id: &str, cx: &App) -> Option<(String, String)> {
        let Some(PaneContent::Browser(browser)) = self.contents.get(id) else { return None };
        let state = browser.read(cx).page.lock().unwrap();
        let url = state.url.clone();
        if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) {
            return None;
        }
        let title = if state.title.trim().is_empty() { self.title(id).title.to_string() } else { state.title.clone() };
        Some((url, title))
    }

    /// The browser pane in tab `id` (for the checks).
    pub fn browser_for_test(&self, id: &str) -> Option<Entity<crate::browser_pane::BrowserPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Browser(browser)) => Some(browser.clone()),
            _ => None,
        }
    }

    /// Reads a web page chip's page: the tab `tab`, else a tab showing `url`.
    pub fn read_web_page(&self, tab: &str, url: &str, cx: &App) -> Task<Result<crate::save_page::PageText, String>> {
        let id = Some(tab.to_owned())
            .filter(|id| self.web_page_of(id, cx).is_some())
            .or_else(|| self.ordered_panes().into_iter().find(|id| self.web_page_of(id, cx).is_some_and(|(shown, _)| shown == url)));
        match id.as_deref().and_then(|id| self.contents.get(id)) {
            Some(PaneContent::Browser(browser)) => crate::save_page::read_page(browser.read(cx), cx),
            _ => Task::ready(Err("its tab was closed".into())),
        }
    }

    /// A terminal pane's scrollback (for the checks).
    pub fn terminal_text_for_test(&self, id: &str, cx: &App) -> Option<String> {
        match self.contents.get(id) {
            Some(PaneContent::Terminal(pane)) => pane.read(cx).terminal().map(|t| t.text().join("\n")),
            _ => None,
        }
    }

    /// The open pane showing `path`, if any.
    fn pane_showing(&self, kind: &str, path: &str) -> Option<&PaneContent> {
        self.ordered_panes()
            .into_iter()
            .find(|id| self.pane(id).is_some_and(|p| p.kind == kind && p.resource.as_deref() == Some(path)))
            .and_then(|id| self.contents.get(&id))
    }

    fn terminal_pane(&self, terminal: &str) -> Option<&PaneContent> {
        self.ordered_panes()
            .into_iter()
            .find(|id| {
                self.pane(id).is_some_and(|p| p.kind == "terminal" && p.state.get("terminalId").and_then(Value::as_str) == Some(terminal))
            })
            .and_then(|id| self.contents.get(&id))
    }

    /// `captureRecords`: live references take their current state.
    pub fn capture_chat_records(&self, records: Vec<ContextRecord>, cx: &App) -> Vec<ContextRecord> {
        records.into_iter().map(|record| self.capture_record(record, cx)).collect()
    }

    fn capture_record(&self, mut record: ContextRecord, cx: &App) -> ContextRecord {
        let path = record.text("path").unwrap_or("").to_owned();
        let disk = || std::fs::read_to_string(self.vault.join(&path)).ok().map(|text| (text, false));
        match record.kind.as_str() {
            "note" => {
                let open = match self.pane_showing("note", &path) {
                    Some(PaneContent::Note(note)) => note.read(cx).chat_text(cx),
                    _ => None,
                };
                records::capture_note(&mut record, open.or_else(disk));
            }
            "code" => {
                let open = match self.pane_showing("code", &path) {
                    Some(PaneContent::Code(code)) => {
                        let code = code.read(cx);
                        code.document().map(|document| (document.read(cx).text().to_string(), code.dirty(cx)))
                    }
                    _ => None,
                };
                records::capture_code(&mut record, open.or_else(disk));
            }
            "document" => {
                let location = match (
                    record.text("format"),
                    self.pane_showing(if record.text("format") == Some("pdf") { "pdf" } else { "epub" }, &path),
                ) {
                    (Some("pdf"), Some(PaneContent::Pdf(pdf))) => format!("page {}", pdf.read(cx).page()),
                    (_, Some(PaneContent::Epub(epub))) => match epub.read(cx).current() {
                        Some(spread) => {
                            let info = &spread.info;
                            let chapter = if info.chapter.is_empty() { String::new() } else { format!("chapter “{}”, ", info.chapter) };
                            format!("{chapter}{}% through the book", (info.fraction * 100.).round() as i64)
                        }
                        None => "not started".into(),
                    },
                    (Some("pdf"), _) => "not open".into(),
                    _ => "not started".into(),
                };
                records::capture_document(&mut record, location);
            }
            "terminal" => {
                let terminal = record.text("terminal").unwrap_or("").to_owned();
                let lines = match self.terminal_pane(&terminal) {
                    Some(PaneContent::Terminal(pane)) => pane.read(cx).terminal().map(|t| (t.text(), t.exited().flatten())),
                    _ => None,
                };
                records::capture_terminal(&mut record, lines);
            }
            _ => {}
        }
        record
    }

    /// What ⌘L adds from a pane (`captureFromPane`): its selection, or the
    /// document (a terminal: the whole terminal).
    pub fn chat_records_from(&self, id: &str, cx: &App) -> Vec<ContextRecord> {
        let Some(pane) = self.pane(id) else { return Vec::new() };
        let path = pane.resource.clone().unwrap_or_default();
        match self.contents.get(id) {
            Some(PaneContent::Terminal(view)) => {
                let terminal = pane.state.get("terminalId").and_then(Value::as_str).unwrap_or("").to_owned();
                let title = pane.state.get("label").and_then(Value::as_str).unwrap_or("Terminal").to_owned();
                let selected = view.read(cx).terminal().and_then(|t| {
                    let text = t.selection_text()?;
                    let lines = t.text();
                    // Its lines, found in the scrollback (counted from 1).
                    let first = text.lines().next().unwrap_or("").trim_end();
                    let start = lines.iter().position(|l| !first.is_empty() && l.contains(first)).map(|i| i + 1).unwrap_or(1);
                    let end = start + text.trim_end().lines().count().saturating_sub(1);
                    records::terminal_selection(&terminal, &title, &text, start, end)
                });
                match selected {
                    Some(record) => vec![record],
                    None if !terminal.is_empty() => vec![records::terminal_mention(&terminal, &title)],
                    None => Vec::new(),
                }
            }
            Some(PaneContent::Note(note)) if !path.is_empty() => {
                let selected =
                    note.read(cx).chat_selection(cx).and_then(|(content, from, to)| records::note_selection(&path, &content, from, to));
                vec![selected.unwrap_or_else(|| records::file_mention(&path))]
            }
            Some(PaneContent::Pdf(pdf)) if !path.is_empty() => {
                let pdf = pdf.read(cx);
                // A marked area first (its picture follows, `on_add_to_chat`).
                if let Some((page, rect)) = pdf.marked_area() {
                    let link = crate::pdf::links::source_link(&path, page, None, None, Some(rect), None);
                    return vec![records::pdf_area(
                        &path,
                        page,
                        pdf.label(page).as_deref(),
                        &pdf.marked_area_text(),
                        rect,
                        link,
                        AREA_PICTURE,
                    )];
                }
                let selected: Vec<ContextRecord> = pdf
                    .passages()
                    .iter()
                    .filter_map(|passage| {
                        let label = pdf.label(passage.page);
                        let link = crate::pdf::links::source_link(&path, passage.page, Some(passage.selection), None, None, None);
                        records::pdf_selection(&path, passage.page, label.as_deref(), &passage.text, link)
                    })
                    .collect();
                if selected.is_empty() { vec![records::file_mention(&path)] } else { selected }
            }
            Some(PaneContent::Epub(epub)) if !path.is_empty() => {
                let epub = epub.read(cx);
                let selected = epub
                    .selection()
                    .filter(|s| !s.dragging)
                    .and_then(|s| records::epub_selection(&path, &epub.title(), &s.cfi, &s.chapter, &s.text));
                vec![selected.unwrap_or_else(|| records::file_mention(&path))]
            }
            Some(PaneContent::Browser(_)) => match self.web_page_of(id, cx) {
                Some((url, title)) => vec![records::web_page_mention(&url, &title, id)],
                None => Vec::new(),
            },
            Some(PaneContent::Code(code)) if !path.is_empty() => {
                let code = code.read(cx);
                // A file's selection with its lines; a notebook's with its
                // cell and the lines within it.
                let selected = match (code.editor(), code.notebook()) {
                    (Some(editor), _) => editor
                        .read(cx)
                        .chat_selection(cx)
                        .and_then(|(text, start, end)| records::code_selection(&path, &text, start, end)),
                    (None, Some(notebook)) => notebook.read(cx).chat_selection(cx).and_then(|(cell, language, text, start, end)| {
                        records::notebook_selection(&path, cell, &language, &text, start, end)
                    }),
                    _ => None,
                };
                vec![selected.unwrap_or_else(|| records::file_mention(&path))]
            }
            _ => Vec::new(),
        }
    }

    /// ⌘L: the active pane's selection or document to the current chat.
    pub(super) fn on_add_to_chat(&mut self, _: &crate::host::AddToChat, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.active_pane() else { return };
        let records = self.chat_records_from(&active, cx);
        if records.is_empty() {
            cx.propagate();
            return;
        }
        // A PDF's marked area: its picture, drawn off the UI thread, joins
        // the chip in the same composer.
        let picture = match self.contents.get(&active) {
            Some(PaneContent::Pdf(pdf)) => pdf.read(cx).marked_area_picture(cx),
            _ => None,
        };
        let Some(target) = self.add_to_chat_view(records, Some(&active), window, cx) else { return };
        if let Some(picture) = picture {
            let target = target.downgrade();
            cx.spawn(async move |_, cx| {
                let Some(png) = picture.await else {
                    log::warn!("chat: the PDF area's picture could not be drawn");
                    return;
                };
                let _ = cx.update(|cx| {
                    if let Some(target) = target.upgrade() {
                        target.add_images(vec![(AREA_PICTURE.into(), png)], cx);
                    }
                });
            })
            .detach();
        }
    }

    /// An area marked on a web page (`browser_pane::annotate`): the page as
    /// a chip that knows the box, and the box's picture as an image.
    pub(super) fn add_marked_area_to_chat(
        &mut self,
        id: &str,
        area: crate::browser_pane::MarkedArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((url, title)) = self.web_page_of(id, cx) else { return };
        let mut record = records::web_page_mention(&url, &title, id);
        match &area.pdf {
            // A PDF the page opened: the page, the box in PDF points and its text.
            Some(mark) => {
                let [x0, y0, x1, y1] = mark.rect;
                record.fields.insert("page".into(), serde_json::json!(mark.page));
                if let Some(label) = mark.label.as_ref().filter(|l| !l.is_empty()) {
                    record.fields.insert("pageLabel".into(), serde_json::json!(label));
                }
                record.fields.insert("area".into(), serde_json::json!({ "x0": x0, "y0": y0, "x1": x1, "y1": y1 }));
                if !mark.text.trim().is_empty() {
                    record.fields.insert("text".into(), serde_json::json!(mark.text.trim()));
                }
            }
            None => {
                let [x, y, width, height] = area.region.map(|v| v.round());
                record.fields.insert("region".into(), serde_json::json!({ "x": x, "y": y, "width": width, "height": height }));
            }
        }
        if let Some(target) = self.add_to_chat_view(vec![record], Some(id), window, cx) {
            target.add_images(vec![("Marked area.png".into(), area.png)], cx);
        }
    }

    /// Puts chips in a chat's composer: the chat a chat pane on screen
    /// shows (the one used last, if it's on screen), else a new chat in the
    /// chat pane, brought up or opened beside `from` (Macklin, November 1,
    /// 2026, after Learn's Add to Tutor: "you should also make add to chat
    /// buttons in the rest of the app work similarly").
    pub fn add_to_chat(&mut self, records: Vec<ContextRecord>, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.add_to_chat_view(records, from, window, cx).is_some()
    }

    /// [`Self::add_to_chat`], giving the chat the chips went to: in tutor
    /// mode, a lesson's tutor ([`Self::add_to_tutor`]).
    pub fn add_to_chat_view(
        &mut self,
        records: Vec<ContextRecord>,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ChatTarget> {
        if crate::host::tutor_mode(cx) {
            return self.add_to_tutor(records, from, window, cx).map(ChatTarget::Tutor);
        }
        self.add_to_chat_pane(records, from, window, cx).map(ChatTarget::Chat)
    }

    /// Tutor mode's Add to chat: the chips go to a lesson's tutor as Learn's
    /// Add to Tutor sends them (`open_tutor`: the chat a Tutor pane on screen
    /// shows, else a new chat with the tutor). The lesson is the one a Tutor
    /// pane on screen shows, else the one a Tutor pane used last shows, else
    /// the one Learn used last.
    fn add_to_tutor(
        &mut self,
        records: Vec<ContextRecord>,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::learn::TutorPane>> {
        let Some(lesson) = self.tutor_mode_lesson(cx) else {
            self.show_status("Tutor mode has no lesson yet: open one in Learn, or turn tutor mode off (⌥⌘L).", cx);
            return None;
        };
        let id = self.open_tutor(&lesson, None, records, from, window, cx)?;
        self.tutor_view(&id)
    }

    /// The lesson tutor mode sends to (also the control centre's line).
    pub(crate) fn tutor_mode_lesson(&self, cx: &App) -> Option<String> {
        let lesson_of = |id: &String| self.tutor_view(id).and_then(|v| v.read(cx).lesson().map(str::to_owned));
        let shown = self.shown_panes().iter().filter_map(lesson_of).next();
        let mut tutors: Vec<String> = self.ordered_panes().into_iter().filter(|id| self.tutor_view(id).is_some()).collect();
        tutors.sort_by_key(|id| std::cmp::Reverse(self.recency.rank(id)));
        shown.or_else(|| tutors.iter().find_map(lesson_of)).or_else(|| crate::learn::explainer::reading::load_last_lesson(&self.vault))
    }

    /// Turns tutor mode on or off ([`apply_tutor_mode`]), saying where Add to chat goes now.
    pub fn set_tutor_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        apply_tutor_mode(&self.vault, on, cx);
        let message = match (on, self.tutor_mode_lesson(cx)) {
            (false, _) => "Tutor mode off: Add to chat goes to the chat.".to_owned(),
            (true, Some(lesson)) => {
                let name = lesson.rsplit('/').next().unwrap_or(&lesson).trim_end_matches(".md").to_owned();
                format!("Tutor mode on: Add to chat goes to the tutor of {name}.")
            }
            (true, None) => "Tutor mode on: open a lesson in Learn for Add to chat to reach its tutor.".to_owned(),
        };
        self.show_status(message, cx);
    }

    pub(super) fn on_toggle_tutor_mode(&mut self, _: &crate::host::ToggleTutorMode, _: &mut Window, cx: &mut Context<Self>) {
        self.set_tutor_mode(!crate::host::tutor_mode(cx), cx);
    }

    /// The Chat applet's side of [`Self::add_to_chat_view`].
    fn add_to_chat_pane(
        &mut self,
        records: Vec<ContextRecord>,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::chat::ChatPane>> {
        let shown: Vec<String> = self.shown_panes().into_iter().filter(|id| self.chat_view(id).is_some()).collect();
        let last = crate::chat::current_chat(cx).map(|chat| chat.entity_id());
        let on_screen = shown
            .iter()
            .find(|id| self.chat_view(id).is_some_and(|v| Some(v.entity_id()) == last))
            .or_else(|| shown.iter().max_by_key(|id| self.recency.rank(id)))
            .cloned();
        let view = match on_screen {
            Some(id) => {
                self.activate(&id, true, window, cx);
                let view = self.chat_view(&id)?;
                view.update(cx, |chat, cx| chat.insert_records(records, window, cx));
                view
            }
            None => {
                // No chat open at all: one joins the pane already on the
                // documents' right as a tab, splitting only when there is
                // none (Macklin, November 3, 2026: "only if one doesn't exist
                // split the pane, and also be intelligent about splitting like
                // add to an existing right split pane instead"). A chat tab
                // anywhere is reused (`open_tool`'s `first_of_kind`).
                let right = (self.first_of_kind("chat").is_none())
                    .then(|| self.document_group(from).or_else(|| self.active_group()))
                    .flatten()
                    .and_then(|origin| pane_layout::geometry::neighbor_group(&self.layout, &origin, pane_layout::geometry::Edge::Right));
                let id = match right {
                    Some(right) if self.show_group(&right, cx) => {
                        let id = self.add(pane_layout::layout::PaneDescriptor::new("chat"), Some(&right), None, false, window, cx);
                        self.activate(&id, true, window, cx);
                        id
                    }
                    _ => self.open_tool("chat", Map::new(), from, window, cx)?,
                };
                let view = self.chat_view(&id)?;
                view.update(cx, |chat, cx| {
                    chat.new_chat(window, cx);
                    chat.insert_records(records, window, cx);
                });
                view
            }
        };
        Some(view)
    }
}

impl PaneWorkspace {
    /// `workspaceState` (Electron's `src/chat/capture.ts`): what is open,
    /// sent with each message as `<workspace_state>` while the chat pane
    /// shares it — the vault, where new notes go, and the notes, PDFs,
    /// books and code files open in tabs (most recently viewed first, at
    /// most 30), which are on screen, a note's unsaved edits, a PDF's page
    /// and a book's place. No document bodies; the same lines as Electron.
    pub fn chat_workspace_state(&self, cx: &App) -> String {
        let visible: Vec<String> = self.layout.visible_groups().iter().filter_map(|g| g.active_view.clone()).collect();
        let mut panes = self.ordered_panes();
        panes.sort_by_key(|id| std::cmp::Reverse(self.recency.rank(id)));
        let mut tabs: Vec<(String, String, String)> = Vec::new();
        for id in panes {
            let Some(pane) = self.pane(&id) else { continue };
            if !matches!(pane.kind.as_str(), "note" | "pdf" | "epub" | "code") {
                continue;
            }
            let Some(path) = pane.resource.clone().filter(|p| !p.is_empty()) else { continue };
            let detail = match (pane.kind.as_str(), self.contents.get(&id)) {
                ("note", Some(PaneContent::Note(note))) => {
                    (if note.read(cx).chat_text(cx).is_some_and(|(_, dirty)| dirty) { "has edits being saved" } else { "" }).to_owned()
                }
                ("note", _) => String::new(),
                ("code", _) => "in the Code applet".into(),
                ("pdf", Some(PaneContent::Pdf(pdf))) => format!("page {}", pdf.read(cx).page()),
                ("pdf", _) => {
                    pane.state.get("page").and_then(Value::as_u64).map(|p| format!("page {p}")).unwrap_or_else(|| "not open".into())
                }
                (_, Some(PaneContent::Epub(epub))) => match epub.read(cx).current() {
                    Some(spread) => {
                        let info = &spread.info;
                        let chapter = if info.chapter.is_empty() { String::new() } else { format!("chapter “{}”, ", info.chapter) };
                        format!("{chapter}{}% through the book", (info.fraction * 100.).round() as i64)
                    }
                    None => "not started".into(),
                },
                _ => "not started".into(),
            };
            let on_screen = if visible.contains(&id) { " [on screen]" } else { "" };
            let detail = if detail.is_empty() { String::new() } else { format!(" ({detail})") };
            tabs.push((pane.kind.clone(), path.clone(), format!("- {}: {path}{on_screen}{detail}", pane.kind)));
            if tabs.len() == 30 {
                break;
            }
        }
        let name = self.vault.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let inbox = crate::appearance::settings(cx).inbox.clone();
        let mut lines = vec![
            format!("vault: {name} ({})", self.vault.display()),
            format!("new notes default to: {}", if inbox.is_empty() { "the vault root" } else { inbox.as_str() }),
        ];
        if let Some((kind, path, _)) = tabs.first() {
            lines.push(format!("most recently viewed: {kind} {path}"));
        }
        if tabs.is_empty() {
            lines.push("open tabs: none".into());
        } else {
            lines.push("open tabs:".into());
            lines.extend(tabs.into_iter().map(|(_, _, line)| line));
        }
        lines.join("\n")
    }
}

/// Tutor mode on or off (the ribbon's button, ⌥⌘L, Settings → Chat): the
/// app-wide flag, saved with `vault`'s Learn state, and every window drawn
/// again so the Add to chat labels follow.
pub fn apply_tutor_mode(vault: &std::path::Path, on: bool, cx: &mut App) {
    if crate::host::tutor_mode(cx) == on {
        return;
    }
    cx.set_global(crate::host::TutorMode(on));
    crate::learn::explainer::reading::save_tutor_mode(vault, on);
    log::info!("workspace: tutor mode {}", if on { "on" } else { "off" });
    cx.refresh_windows();
}
