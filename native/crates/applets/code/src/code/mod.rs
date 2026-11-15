//! The Code applet (docs/code.md; `src/code/CodePane.tsx`, `code.css`): a pane
//! with a file edits it in a [`CodeEditor`] over a shared [`document::CodeDocument`],
//! with the banner for a file that can't be read and the status bar (position, indentation,
//! language, problems, the language server, saved state); a pane without
//! one is the start page ([`start::CodeStart`]), which creates files in the
//! Code folder and lists the vault's code files.
//!
//! - [`document`]: the file (a text CRDT shared with note views), autosave,
//!   merging disk changes, problems, colours.
//! - [`editor`], [`element`], [`popups`], [`find`], [`goto`]: the editor;
//!   its rows on screen (folds and word wrap) are `code_model::display`'s.
//! - [`service`]: the vault's language servers and open documents.
//! - [`settings`]: Settings → Code's controls.
//! - `check`: the off-screen check (`NOTOLIBRA_CODE_TEST`).

pub mod docs_view;
pub mod document;
mod editor;
mod element;
pub mod features;
mod find;
mod goto;
mod history;
pub mod notebook;
pub mod popups;
pub mod service;
pub mod settings;
pub mod start;
mod vim;

pub use editor::{CodeEditor, Command, EditorEvent};
pub use features::EditorFeatures;

use document::{CodeDocument, DocumentEvent};
use gpui_kit::{prelude::FluentBuilder as _, *};
use std::path::PathBuf;

/// The code and terminal font. Both Electron applets ask for `'SF Mono',
/// Menlo`, but Chromium can't see SF Mono (it lives inside Terminal.app), so
/// what they draw is Menlo; the native applets draw the same.
pub use crate::app_theme::MONO;

/// What a Code pane asks of the workspace.
#[derive(Clone)]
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
    /// A new terminal tab beside this one, starting in this folder (the
    /// file's).
    OpenTerminal(PathBuf),
    /// A web page (a link in a hover's docs): a browser tab beside this one.
    OpenWeb(String),
    /// Code home in this tab, at the folder of the file it showed.
    OpenHome,
}

impl EventEmitter<CodePaneEvent> for CodePane {}

enum Content {
    Start(Entity<start::CodeStart>),
    File {
        document: Entity<CodeDocument>,
        editor: Entity<CodeEditor>,
    },
    /// A Jupyter notebook (`.ipynb`), as cells.
    Notebook(Entity<notebook::NotebookView>),
    Failed(String),
}

pub struct CodePane {
    vault: PathBuf,
    path: Option<String>,
    /// Where the pane was drawn, for verification runs' pictures.
    pub bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    content: Content,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl CodePane {
    /// The pane for `path` (vault-relative), or the start page. Without
    /// `language` (a tab opened by Learn's Open in Code) its editor shows no
    /// language features and starts no language server for the file.
    pub fn new(vault: PathBuf, path: Option<String>, language: bool, window: &mut Window, cx: &mut Context<Self>) -> CodePane {
        let mut subscriptions = Vec::new();
        let content = match &path {
            None => {
                let start = cx.new(|cx| start::CodeStart::new(vault.clone(), window, cx));
                subscriptions.push(cx.subscribe(&start, |_, _, event: &CodePaneEvent, cx| cx.emit(event.clone())));
                Content::Start(start)
            }
            // The notebook's file is a Code document like any code file:
            // saved by ⌘S, not as it changes.
            Some(path) if code_model::is_notebook_path(path) => match service::document(&vault, path, cx) {
                Ok(file) => {
                    let view = cx.new(|cx| notebook::NotebookView::new(vault.clone(), path.clone(), file.clone(), window, cx));
                    subscriptions.push(cx.subscribe(&view, |_, _, event: &CodePaneEvent, cx| cx.emit(event.clone())));
                    // The tab's unsaved dot: the pane changes when the
                    // notebook's unsaved state does (edits wait in the view,
                    // then the file), not on every keystroke.
                    let last = std::rc::Rc::new(std::cell::Cell::new(false));
                    let changed = {
                        let (view, last) = (view.downgrade(), last.clone());
                        move |cx: &mut Context<CodePane>| {
                            let Some(view) = view.upgrade() else { return };
                            let dirty = view.read(cx).dirty(cx);
                            if dirty != last.get() {
                                last.set(dirty);
                                cx.notify();
                            }
                        }
                    };
                    let on_view = changed.clone();
                    subscriptions.push(cx.observe(&view, move |_, _, cx| on_view(cx)));
                    subscriptions.push(cx.subscribe(&file, move |_, _, event: &DocumentEvent, cx| {
                        if matches!(event, DocumentEvent::Status | DocumentEvent::Changed { .. }) {
                            changed(cx);
                        }
                    }));
                    Content::Notebook(view)
                }
                Err(error) => Content::Failed(error),
            },
            Some(path) => match service::document_with(&vault, path, language, cx) {
                Ok(document) => {
                    let features = if language { EditorFeatures::full() } else { EditorFeatures::no_language() };
                    let editor = cx.new(|cx| CodeEditor::with_features(document.clone(), features, window, cx));
                    subscriptions.push(cx.subscribe(&editor, |_, _, event: &EditorEvent, cx| match event {
                        EditorEvent::Selection => cx.notify(),
                        EditorEvent::OpenLocation { path, line, character } => {
                            cx.emit(CodePaneEvent::OpenFile { path: path.clone(), location: Some((*line, *character)) })
                        }
                        EditorEvent::Notice(text) => cx.emit(CodePaneEvent::Notice(text.clone())),
                        EditorEvent::Used => cx.emit(CodePaneEvent::Used),
                        EditorEvent::OpenWeb(url) => cx.emit(CodePaneEvent::OpenWeb(url.clone())),
                        EditorEvent::LeaveCell { .. } => {}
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
        CodePane { vault, path, bounds: Default::default(), content, focus_handle: cx.focus_handle(), _subscriptions: subscriptions }
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// The pane's own focus (a second Escape in Vim mode lands here), for
    /// verification runs.
    pub fn pane_focus_for_test(&self) -> FocusHandle {
        self.focus_handle.clone()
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

    pub fn notebook(&self) -> Option<Entity<notebook::NotebookView>> {
        match &self.content {
            Content::Notebook(view) => Some(view.clone()),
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
            Content::Notebook(view) => view.read(cx).focus_handle(cx),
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

    /// Back (`direction` < 0) or forward through the editor's jumps
    /// (`history`); false when there is none that way.
    pub fn history(&mut self, direction: i32, cx: &mut Context<Self>) -> bool {
        match &self.content {
            Content::File { editor, .. } => editor.update(cx, |editor, cx| editor.go_in_history(direction < 0, cx)),
            _ => false,
        }
    }

    /// Saves pending edits (a close or quit prompt's Save, file operations).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        match &self.content {
            Content::File { document, .. } => document.update(cx, |document, cx| document.flush(cx)),
            Content::Notebook(view) => view.update(cx, |view, cx| view.flush(cx)),
            _ => Ok(()),
        }
    }

    /// Don't Save: drops the file's unsaved edits.
    pub fn revert(&mut self, cx: &mut Context<Self>) {
        match &self.content {
            Content::File { document, .. } => document.update(cx, |document, cx| document.revert(cx)),
            Content::Notebook(view) => view.update(cx, |view, cx| view.revert(cx)),
            _ => {}
        }
    }

    /// Whether the tab shows the unsaved dot.
    pub fn dirty(&self, cx: &App) -> bool {
        match &self.content {
            Content::File { document, .. } => document.read(cx).dirty,
            Content::Notebook(view) => view.read(cx).dirty(cx),
            _ => false,
        }
    }

    fn status_bar(&self, editor: &Entity<CodeEditor>, document: &Entity<CodeDocument>, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let (line, column, selected) = editor.read(cx).position();
        let home = home_button(cx);
        let indent = indent_menu(editor, document, cx);
        let document = document.read(cx);
        let plural = |count: usize, word: &str| format!("{count} {word}{}", if count == 1 { "" } else { "s" });
        let (errors, warnings) = (document.errors(), document.warnings());
        let server = &document.server;
        let saved = if document.error.is_some() {
            "Not saved"
        } else if document.dirty {
            "Unsaved"
        } else {
            "Saved"
        };
        let mut bar = div()
            .flex()
            .flex_none()
            .gap(px(14.))
            .items_center()
            .h(px(24.))
            .px(px(12.))
            .border_t_1()
            .border_color(c.border)
            .bg(c.surface_sunken)
            .text_color(c.muted_foreground)
            .text_size(px(11.5))
            .whitespace_nowrap()
            .overflow_hidden()
            // Back to Code home, at this file's folder.
            .child(div().ml(px(-6.)).child(home))
            // Vim mode's badge and the keys typed so far (`d2`).
            .children(editor.read(cx).vim_badge().map(|(badge, pending)| {
                div().flex().items_center().gap(px(6.)).child(badge).child(div().font_family(::ui::MONO).child(pending))
            }))
            .child(format!("Ln {line}, Col {column}{}", if selected > 0 { format!(" ({selected} selected)") } else { String::new() }))
            .child(indent)
            .child(document.language.name);

        if errors > 0 || warnings > 0 {
            let next = editor.clone();
            let hover = c.foreground;
            bar = bar.child(
                div()
                    .id("code-problems")
                    .cursor_pointer()
                    .text_color(if errors > 0 { c.danger } else { c.warning })
                    .hover(move |s| s.text_color(hover))
                    .tooltip(|window, cx| ::ui::Tip::new("Next problem").shortcut("F8").build(window, cx))
                    .child(format!("{}, {}", plural(errors, "error"), plural(warnings, "warning")))
                    .on_click(move |_, window, cx| {
                        next.update(cx, |editor, cx| editor.next_problem(true, cx));
                        let handle = next.read(cx).focus_handle(cx);
                        window.focus(&handle, cx);
                    }),
            );
        }
        // The language menu: the server's name and state; its menu turns
        // language servers (⌥L) and suggestions as you type on or off.
        let label = if !service::enabled(cx) {
            Some(("Language servers off".to_owned(), false))
        } else if server.status != code_lsp::Status::None {
            let name = server.server.clone().unwrap_or_else(|| "Language server".into());
            let suffix = match server.status {
                code_lsp::Status::Starting => " starting…",
                code_lsp::Status::Missing => " not installed",
                code_lsp::Status::Failed => " stopped",
                _ => "",
            };
            Some((format!("{name}{suffix}"), matches!(server.status, code_lsp::Status::Missing | code_lsp::Status::Failed)))
        } else {
            None
        };
        if let Some((label, trouble)) = label {
            let pane = cx.entity().downgrade();
            let settings: std::rc::Rc<dyn Fn(&mut Window, &mut App)> = std::rc::Rc::new(move |_, cx| {
                let _ = pane.update(cx, |_, cx| cx.emit(CodePaneEvent::OpenSettings));
            });
            bar = bar.child(service::language_menu("code-server", label, trouble, true, settings, cx));
        }
        let folder = document.absolute.parent().map(std::path::Path::to_owned);
        let marked = self.path.as_deref().is_some_and(|p| start::is_bookmarked(&self.vault, p, false));
        bar.child(div().ml_auto().child(saved))
            .when_some(self.path.clone(), |bar, path| {
                bar.child(
                    ::ui::Button::new("code-bookmark")
                        .when(marked, |b| b.leading(::ui::Icon::filled("bookmark")))
                        .when(!marked, |b| b.icon("bookmark"))
                        .quiet()
                        .xsmall()
                        .tooltip(if marked { "Remove bookmark" } else { "Bookmark (Code home’s sidebar)" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            start::toggle_bookmark(&this.vault, &path, false);
                            cx.notify();
                        })),
                )
            })
            .when_some(folder, |bar, folder| {
                bar.child(
                    ::ui::Button::new("code-terminal")
                        .icon("square-terminal")
                        .quiet()
                        .xsmall()
                        .tooltip("New terminal in this file’s folder")
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(CodePaneEvent::OpenTerminal(folder.clone())))),
                )
            })
    }

    /// The banner for a file whose new text on disk can't be read (not
    /// UTF-8, too large). Every readable change merges instead
    /// (`crate::text_files`), so this is the only one.
    fn unreadable_banner(&self, document: &Entity<CodeDocument>, reason: String, _: &mut Context<Self>) -> impl IntoElement {
        let keep_mine = document.clone();
        let actions = div().flex().gap(px(8.)).child(
            ::ui::Button::new("code-keep-mine")
                .label("Keep my edits")
                .outline()
                .xsmall()
                .on_click(move |_, _, cx| keep_mine.update(cx, |d, cx| d.overwrite(cx))),
        );
        div().mx(px(10.)).mt(px(8.)).child(
            ::ui::Callout::new(format!("{reason} Your edits are kept here, not saved over it."))
                .title("This file can’t be read from disk.")
                .tone(::ui::Tone::Warning)
                .action(actions),
        )
    }
}

impl Focusable for CodePane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus_target(cx)
    }
}

impl Render for CodePane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let bounds = self.bounds.clone();
        let root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(c.document)
            .text_color(c.document_foreground)
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        match &self.content {
            Content::Start(start) => root.child(start.clone()).into_any_element(),
            Content::Notebook(view) => root.child(view.clone()).into_any_element(),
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
                        .text_color(c.muted_foreground)
                        .child(::ui::Icon::new("code-xml").color(c.muted_foreground))
                        .child(format!("Couldn’t open {name}."))
                        .child(div().text_size(px(11.)).max_w(px(320.)).text_center().child(error.clone())),
                )
                .into_any_element()
            }
            Content::File { document, editor } => {
                let (document, editor) = (document.clone(), editor.clone());
                let unreadable = document.read(cx).unreadable.clone();
                let mut style = StyleRefinement::default();
                style.size.width = Some(relative(1.).into());
                style.size.height = Some(relative(1.).into());
                let body = div().relative().flex_1().min_h_0().child(AnyView::from(editor.clone()).cached(style));
                let focus_editor = editor.clone();
                // Vim mode: a second Escape in normal mode (the editor has
                // nothing left to undo and passes it up) focuses the pane;
                // `i` or `a` go back. Regular mode passes Escape on as before.
                root.key_context("CodePane")
                    .track_focus(&self.focus_handle)
                    .on_action(cx.listener(|this, _: &editor::SingleCursor, window, cx| {
                        if crate::vim_mode::enabled(cx) && !this.focus_handle.is_focused(window) {
                            window.focus(&this.focus_handle, cx);
                        } else {
                            cx.propagate();
                        }
                    }))
                    .on_action(move |_: &crate::vim_layer::EnterText, window, cx| {
                        let focus = focus_editor.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    })
                    .when_some(unreadable, |root, reason| root.child(self.unreadable_banner(&document, reason, cx)))
                    .child(body)
                    .child(self.status_bar(&editor, &document, cx))
                    .into_any_element()
            }
        }
    }
}

/// Code home in this tab: the status bar's first button, and the notebook
/// toolbar's.
pub(crate) fn home_button<T: EventEmitter<CodePaneEvent>>(cx: &mut Context<T>) -> ::ui::Button {
    ::ui::Button::new("code-home")
        .icon("house")
        .quiet()
        .xsmall()
        .tooltip("Code home")
        .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenHome)))
}

/// The status bar's "Spaces: 4": a menu to indent with spaces or tabs, the
/// size, going back to what the file uses, and converting the file.
fn indent_menu(editor: &Entity<CodeEditor>, document: &Entity<CodeDocument>, cx: &App) -> impl IntoElement {
    use ::ui::menu::DropdownMenu as _;
    let indent = document.read(cx).indent;
    let detected = document.read(cx).detected_indent();
    let label = format!("{}: {}", if indent.tabs { "Tabs" } else { "Spaces" }, indent.size);
    let (editor, entity) = (editor.clone(), document.clone());
    ::ui::Button::new("code-indent")
        .label(label)
        .quiet()
        .xsmall()
        .h(px(18.))
        .px(px(4.))
        .text_size(px(11.5))
        .tooltip("Indentation")
        .dropdown_menu(move |menu, _, _| {
            use ::ui::menu::MenuItem;
            let set = |to: code_model::IndentConfig| {
                let document = entity.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| document.update(cx, |d, cx| d.set_indent(to, cx))
            };
            let mut menu = menu
                .item(
                    MenuItem::new("Indent with spaces")
                        .checked(!indent.tabs)
                        .on_click(set(code_model::IndentConfig { tabs: false, ..indent })),
                )
                .item(
                    MenuItem::new("Indent with tabs").checked(indent.tabs).on_click(set(code_model::IndentConfig { tabs: true, ..indent })),
                )
                .separator();
            for size in [2, 3, 4, 8] {
                let label = if indent.tabs { format!("Tab width {size}") } else { format!("{size} spaces") };
                menu =
                    menu.item(MenuItem::new(label).checked(indent.size == size).on_click(set(code_model::IndentConfig { size, ..indent })));
            }
            let detected_label = format!("Use the file’s ({}: {})", if detected.tabs { "Tabs" } else { "Spaces" }, detected.size);
            let convert = editor.clone();
            menu.separator().item(MenuItem::new(detected_label).disabled(detected == indent).on_click(set(detected))).item(
                MenuItem::new("Convert the file’s indentation")
                    .disabled(detected == indent)
                    .on_click(move |_, _, cx| convert.update(cx, |e, cx| e.convert_indentation(cx))),
            )
        })
}

/// What `app_core` asks of the Code applet at startup: notebooks merge by
/// cell (`.ipynb`'s record format, `crate::note_applet`).
pub fn init() {
    app_core::note_applet::register_record_format(".ipynb", &::notebook::NotebookFormat);
}

/// The vault's code files (`linkPaths` filtered by `isCodePath`, plus
/// files opened in Code), with
/// each one's last change on disk in ms, sorted by path, from the vault
/// index's catalog (hidden folders aren't in it). At most 20,000. Blocking
/// until the index's first scan (briefly); off the UI thread.
pub fn code_entries(vault: &std::path::Path) -> Vec<(String, i64)> {
    let index = crate::index::of(vault);
    index.wait_ready(std::time::Duration::from_secs(5));
    // Files of other types once opened in Code count too.
    let opened = start::opened_files(vault);
    let mut files: Vec<(String, i64)> = index
        .catalog()
        .files()
        .filter(|e| code_model::is_code_path(&e.path) || opened.contains_key(&e.path))
        .take(20_000)
        .map(|e| (e.path.clone(), e.stamp.modified / 1_000_000))
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}
