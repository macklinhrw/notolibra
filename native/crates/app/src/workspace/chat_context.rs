//! What the Chat applet asks of the workspace for context (docs/native-chat.md,
//! M3; Electron's `src/chat/capture.ts` and `bridge.ts`):
//!
//! - **`@` candidates:** open terminals, then the files open in tabs.
//! - **Capture at send:** live references read the open view's current text
//!   (unsaved edits included) or the file, a reader's location, a
//!   terminal's recent output.
//! - **⌘L (`AddToChat`):** the active pane's selection, or the document
//!   itself, goes to the current chat as chips — from notes, PDFs, books,
//!   code and terminals. The current chat is the last one used, else the
//!   first open one, else a new one beside the documents.

use super::{PaneContent, PaneWorkspace};
use crate::chat::records;
use chat_model::ContextRecord;
use gpui_kit::*;
use serde_json::{Map, Value};

/// What `@` offers besides the vault's files.
#[derive(Clone, Debug, Default)]
pub struct MentionSources {
    /// Open terminals: (terminal id, title).
    pub terminals: Vec<(String, String)>,
    /// Vault-relative paths of files open in tabs, most recently viewed first.
    pub open: Vec<String>,
}

impl PaneWorkspace {
    /// Open terminals and open files, for the composer's `@` menu.
    pub fn chat_mention_sources(&self) -> MentionSources {
        let mut sources = MentionSources::default();
        for id in self.ordered_panes() {
            let Some(pane) = self.pane(&id) else { continue };
            match pane.kind.as_str() {
                "terminal" => {
                    let (Some(terminal), title) = (pane.state.get("terminalId").and_then(Value::as_str), pane.state.get("label").and_then(Value::as_str).unwrap_or("Terminal")) else { continue };
                    sources.terminals.push((terminal.to_owned(), title.to_owned()));
                }
                "note" | "pdf" | "epub" | "code" => {
                    if let Some(path) = pane.resource.as_ref().filter(|p| records::mentionable(p))
                        && !sources.open.contains(path)
                    {
                        sources.open.push(path.clone());
                    }
                }
                _ => {}
            }
        }
        sources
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
        self.ordered_panes().into_iter().find(|id| self.pane(id).is_some_and(|p| p.kind == kind && p.resource.as_deref() == Some(path))).and_then(|id| self.contents.get(&id))
    }

    fn terminal_pane(&self, terminal: &str) -> Option<&PaneContent> {
        self.ordered_panes()
            .into_iter()
            .find(|id| self.pane(id).is_some_and(|p| p.kind == "terminal" && p.state.get("terminalId").and_then(Value::as_str) == Some(terminal)))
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
                let location = match (record.text("format"), self.pane_showing(if record.text("format") == Some("pdf") { "pdf" } else { "epub" }, &path)) {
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
                let selected = note.read(cx).chat_selection(cx).and_then(|(content, from, to)| records::note_selection(&path, &content, from, to));
                vec![selected.unwrap_or_else(|| records::file_mention(&path))]
            }
            Some(PaneContent::Pdf(pdf)) if !path.is_empty() => {
                let pdf = pdf.read(cx);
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
                let selected = epub.selection().filter(|s| !s.dragging).and_then(|s| records::epub_selection(&path, &epub.title(), &s.cfi, &s.chapter, &s.text));
                vec![selected.unwrap_or_else(|| records::file_mention(&path))]
            }
            Some(PaneContent::Code(code)) if !path.is_empty() => {
                let code = code.read(cx);
                let selected = code.editor().zip(code.document()).and_then(|(editor, document)| {
                    let rope = document.read(cx).text();
                    let selection = editor.read(cx).selections().into_iter().find(|s| !s.is_empty())?;
                    let (start, end) = (selection.start(), selection.end());
                    let text = rope.byte_slice(start..end).to_string();
                    let last = if end > start && rope.byte(end - 1) == b'\n' { end - 1 } else { end };
                    records::code_selection(&path, &text, rope.byte_to_line(start) + 1, rope.byte_to_line(last) + 1)
                });
                vec![selected.unwrap_or_else(|| records::file_mention(&path))]
            }
            _ => Vec::new(),
        }
    }

    /// ⌘L: the active pane's selection or document to the current chat.
    pub(super) fn on_add_to_chat(&mut self, _: &crate::chat::AddToChat, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.active_pane() else { return };
        let records = self.chat_records_from(&active, cx);
        if records.is_empty() {
            cx.propagate();
            return;
        }
        self.add_to_chat(records, Some(&active), window, cx);
    }

    /// Puts chips in the current chat's composer, opening a chat if none is open.
    pub fn add_to_chat(&mut self, records: Vec<ContextRecord>, from: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let current = crate::chat::current_chat(cx).and_then(|chat| self.ordered_panes().into_iter().find(|id| self.chat_view(id).is_some_and(|view| view.entity_id() == chat.entity_id())));
        let id = match current {
            Some(id) => {
                self.activate(&id, true, window, cx);
                Some(id)
            }
            None => self.open_tool("chat", Map::new(), from, window, cx),
        };
        let Some(view) = id.as_ref().and_then(|id| self.chat_view(id)) else { return false };
        view.update(cx, |chat, cx| chat.insert_records(records, window, cx));
        true
    }
}
