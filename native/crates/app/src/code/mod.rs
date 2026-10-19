//! The Code applet (docs/code.md; `src/code/CodePane.tsx`, `code.css`): a pane
//! with a file edits it in a [`CodeEditor`] over a shared [`document::CodeDocument`],
//! with the conflict banner and the status bar (position, indentation,
//! language, problems, the language server, saved state); a pane without
//! one is the start page ([`start::CodeStart`]), which creates files in the
//! Code folder and lists the vault's code files.
//!
//! - [`document`]: the file, autosave, conflicts, problems, colours.
//! - [`editor`], [`element`], [`popups`], [`find`]: the editor.
//! - [`service`]: the vault's language servers and open documents.
//! - [`settings`]: Settings → Code's controls.
//! - `check`: the off-screen check (`NOTOLIBRA_CODE_TEST`).

#[cfg(target_os = "macos")]
pub mod check;
pub mod document;
mod editor;
mod element;
mod find;
mod popups;
pub mod service;
pub mod settings;
mod start;

pub use editor::{CodeEditor, Command, EditorEvent};

use document::{CodeDocument, DocumentEvent};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use std::path::PathBuf;

/// The code and terminal font. Both Electron applets ask for `'SF Mono',
/// Menlo`, but Chromium can't see SF Mono (it lives inside Terminal.app), so
/// what they draw is Menlo; the native applets draw the same.
pub const MONO: &str = "Menlo";

pub fn init(cx: &mut App) {
    editor::init(cx);
}

/// What a Code pane asks of the workspace.
pub enum CodePaneEvent {
    /// Open a vault file (a definition elsewhere, a file from the start
    /// page), at a line and UTF-16 character.
    OpenFile { path: String, location: Option<(usize, usize)> },
    /// A message for the status line.
    Notice(String),
    /// Settings → Code.
    OpenSettings,
    /// The pane was used: a preview tab is kept.
    Used,
}

impl EventEmitter<CodePaneEvent> for CodePane {}

enum Content {
    Start(Entity<start::CodeStart>),
    File { document: Entity<CodeDocument>, editor: Entity<CodeEditor> },
    Failed(String),
}

pub struct CodePane {
    path: Option<String>,
    /// Where the pane was drawn, for verification runs' pictures.
    pub bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    content: Content,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl CodePane {
    /// The pane for `path` (vault-relative), or the start page.
    pub fn new(vault: PathBuf, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> CodePane {
        let mut subscriptions = Vec::new();
        let content = match &path {
            None => {
                let start = cx.new(|cx| start::CodeStart::new(vault.clone(), window, cx));
                subscriptions.push(cx.subscribe(&start, |_, _, event: &CodePaneEvent, cx| cx.emit(match event {
                    CodePaneEvent::OpenFile { path, location } => CodePaneEvent::OpenFile { path: path.clone(), location: *location },
                    CodePaneEvent::Notice(text) => CodePaneEvent::Notice(text.clone()),
                    CodePaneEvent::OpenSettings => CodePaneEvent::OpenSettings,
                    CodePaneEvent::Used => CodePaneEvent::Used,
                })));
                Content::Start(start)
            }
            Some(path) => match service::document(&vault, path, cx) {
                Ok(document) => {
                    let editor = cx.new(|cx| CodeEditor::new(document.clone(), window, cx));
                    subscriptions.push(cx.subscribe(&editor, |_, _, event: &EditorEvent, cx| match event {
                        EditorEvent::Selection => cx.notify(),
                        EditorEvent::OpenLocation { path, line, character } => cx.emit(CodePaneEvent::OpenFile { path: path.clone(), location: Some((*line, *character)) }),
                        EditorEvent::Notice(text) => cx.emit(CodePaneEvent::Notice(text.clone())),
                        EditorEvent::Used => cx.emit(CodePaneEvent::Used),
                    }));
                    subscriptions.push(cx.subscribe(&document, |_, _, event: &DocumentEvent, cx| {
                        if matches!(event, DocumentEvent::Status | DocumentEvent::Changed { .. }) {
                            cx.notify();
                        }
                    }));
                    Content::File { document, editor }
                }
                Err(error) => Content::Failed(error),
            },
        };
        CodePane { path, bounds: Default::default(), content, focus_handle: cx.focus_handle(), _subscriptions: subscriptions }
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn editor(&self) -> Option<Entity<CodeEditor>> {
        match &self.content {
            Content::File { editor, .. } => Some(editor.clone()),
            _ => None,
        }
    }

    pub fn document(&self) -> Option<Entity<CodeDocument>> {
        match &self.content {
            Content::File { document, .. } => Some(document.clone()),
            _ => None,
        }
    }

    pub fn start(&self) -> Option<Entity<start::CodeStart>> {
        match &self.content {
            Content::Start(start) => Some(start.clone()),
            _ => None,
        }
    }

    /// The handle a click on the tab or ⌘[ focuses.
    pub fn focus_target(&self, cx: &App) -> FocusHandle {
        match &self.content {
            Content::File { editor, .. } => editor.read(cx).focus_handle(cx),
            Content::Start(start) => start.read(cx).focus_handle(cx),
            Content::Failed(_) => self.focus_handle.clone(),
        }
    }

    /// Puts the cursor at a line and UTF-16 character (a definition, a new
    /// file's template) and focuses the editor.
    pub fn reveal(&mut self, line: usize, character: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Content::File { editor, .. } = &self.content {
            editor.update(cx, |editor, cx| editor.reveal_position(line, character, cx));
            let handle = editor.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    /// Saves pending edits (closing, file operations, quitting).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        match &self.content {
            Content::File { document, .. } => document.update(cx, |document, cx| document.flush(cx)),
            _ => Ok(()),
        }
    }

    /// Whether the tab shows the unsaved dot.
    pub fn dirty(&self, cx: &App) -> bool {
        match &self.content {
            Content::File { document, .. } => document.read(cx).dirty,
            _ => false,
        }
    }

    fn status_bar(&self, editor: &Entity<CodeEditor>, document: &Entity<CodeDocument>, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx).clone();
        let (line, column, selected) = editor.read(cx).position();
        let document = document.read(cx);
        let plural = |count: usize, word: &str| format!("{count} {word}{}", if count == 1 { "" } else { "s" });
        let (errors, warnings) = (document.errors(), document.warnings());
        let server = &document.server;
        let saved = if document.error.is_some() { "Not saved" } else if document.dirty { "Unsaved" } else { "Saved" };
        let mut bar = div()
            .flex()
            .flex_none()
            .gap(px(14.))
            .items_center()
            .h(px(24.))
            .px(px(12.))
            .border_t_1()
            .border_color(c[Var::Border])
            .bg(c[Var::Sidebar])
            .text_color(c[Var::Muted])
            .text_size(px(11.5))
            .whitespace_nowrap()
            .overflow_hidden()
            .child(format!("Ln {line}, Col {column}{}", if selected > 0 { format!(" ({selected} selected)") } else { String::new() }))
            .child(format!("{}: {}", if document.indent.tabs { "Tabs" } else { "Spaces" }, document.indent.size))
            .child(document.language.name);
        if errors > 0 || warnings > 0 {
            bar = bar.child(div().text_color(c[Var::Danger]).child(format!("{}, {}", plural(errors, "error"), plural(warnings, "warning"))));
        }
        if server.status != code_lsp::Status::None {
            let name = server.server.clone().unwrap_or_else(|| "Language server".into());
            let suffix = match server.status {
                code_lsp::Status::Starting => " starting…",
                code_lsp::Status::Missing => " not installed",
                code_lsp::Status::Failed => " stopped",
                _ => "",
            };
            let trouble = matches!(server.status, code_lsp::Status::Missing | code_lsp::Status::Failed);
            let hover = c[Var::Text];
            let message = server.message.clone();
            bar = bar.child(
                div()
                    .id("code-server")
                    .cursor_pointer()
                    .text_color(if trouble { c[Var::Warning] } else { c[Var::Muted] })
                    .hover(move |s| s.text_color(hover))
                    .when_some(message, |d, message| d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(message.clone()).build(window, cx)))
                    .child(format!("{name}{suffix}"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
            );
        }
        bar.child(div().ml_auto().child(saved))
    }

    /// `.conflict-banner`: the file changed on disk under unsaved edits.
    fn conflict_banner(&self, document: &Entity<CodeDocument>, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx).clone();
        let (keep_disk, keep_mine) = (document.clone(), document.clone());
        let button = |id: &'static str, label: &'static str| {
            Button::new(id).label(label).small().outline().border_color(c[Var::WarningBorder]).text_size(px(11.))
        };
        div()
            .mx(px(10.))
            .mt(px(8.))
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .items_center()
            .px(px(18.))
            .py(px(12.))
            .bg(c[Var::WarningSurface])
            .text_color(c[Var::Warning])
            .border_t_1()
            .border_color(c[Var::WarningBorder])
            .text_size(px(12.))
            .child(div().child(div().font_weight(FontWeight::SEMIBOLD).child("This file changed on disk.")).child(div().mt(px(3.)).child("Your edits haven’t been saved over it.")))
            .child(button("code-load-disk", "Load disk version").on_click(move |_, _, cx| keep_disk.update(cx, |d, cx| d.resolve_conflict(false, cx))))
            .child(button("code-keep-mine", "Keep my edits").on_click(move |_, _, cx| keep_mine.update(cx, |d, cx| d.resolve_conflict(true, cx))))
    }
}

impl Focusable for CodePane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus_target(cx)
    }
}

impl Render for CodePane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx).clone();
        let bounds = self.bounds.clone();
        let root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(c[Var::NoteSurface])
            .text_color(c[Var::NoteText])
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        match &self.content {
            Content::Start(start) => root.child(start.clone()).into_any_element(),
            Content::Failed(error) => {
                let name = self.path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or("this file").to_owned();
                root.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .p(px(24.))
                        .text_color(c[Var::Muted])
                        .child(crate::icons::icon("code-xml", crate::icons::DEFAULT, c[Var::Muted]))
                        .child(format!("Couldn’t open {name}."))
                        .child(div().text_size(px(11.)).max_w(px(320.)).text_center().child(error.clone())),
                )
                .into_any_element()
            }
            Content::File { document, editor } => {
                let (document, editor) = (document.clone(), editor.clone());
                let conflict = document.read(cx).conflict;
                let mut style = StyleRefinement::default();
                style.size.width = Some(relative(1.).into());
                style.size.height = Some(relative(1.).into());
                let body = div().relative().flex_1().min_h_0().child(AnyView::from(editor.clone()).cached(style));
                root.when(conflict, |root| root.child(self.conflict_banner(&document, cx)))
                    .child(body)
                    .child(self.status_bar(&editor, &document, cx))
                    .into_any_element()
            }
        }
    }
}

/// The vault's code files (`linkPaths` filtered by `isCodePath`), sorted,
/// from the vault index's catalog (hidden folders aren't in it). At most
/// 5,000. Blocking until the index's first scan (briefly); off the UI thread.
pub fn code_files(vault: &std::path::Path) -> Vec<String> {
    let index = crate::index::of(vault);
    index.wait_ready(std::time::Duration::from_secs(5));
    index.catalog().files().filter(|e| code_model::is_code_path(&e.path)).take(5000).map(|e| e.path.clone()).collect()
}
