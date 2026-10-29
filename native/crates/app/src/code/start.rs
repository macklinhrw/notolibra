//! The Code applet's start page (`CodeStart` in `src/code/CodePane.tsx`,
//! `.code-start` in `code.css`): a new file in the Code folder (a name, which
//! may include subfolders, and a language, whose template it starts from),
//! the code files in that folder, then those elsewhere in the vault.

use super::CodePaneEvent;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use std::path::PathBuf;

impl EventEmitter<CodePaneEvent> for CodeStart {}

pub struct CodeStart {
    vault: PathBuf,
    name: Entity<InputState>,
    language: &'static str,
    error: Option<String>,
    files: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

/// The language last used for a new file (`code:new-language`), kept in the
/// support folder.
fn remembered_language() -> &'static str {
    let file = crate::vaults::support_dir().map(|d| d.join("code-new-language"));
    let saved = file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    code_model::CODE_LANGUAGES.iter().find(|l| l.creatable && l.id == saved.trim()).map_or("python", |l| l.id)
}

fn remember_language(id: &str) {
    if let Some(dir) = crate::vaults::support_dir() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("code-new-language"), id);
    }
}

impl CodeStart {
    pub fn new(vault: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> CodeStart {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("two_sum or Interview Prep/two_sum"));
        let subscriptions = vec![cx.subscribe_in(&name, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } => this.create(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        })];
        let mut this = CodeStart { vault, name, language: remembered_language(), error: None, files: Vec::new(), _subscriptions: subscriptions };
        this.refresh(cx);
        this
    }

    /// Lists the vault's code files on a background thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let task = cx.background_spawn(async move { super::code_files(&vault) });
        cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                this.files = files;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }

    /// `codeFolder || defaultCodeFolder`, without its slashes.
    fn folder(cx: &App) -> String {
        let folder = &crate::appearance::settings(cx).code_folder;
        if folder.is_empty() { code_model::DEFAULT_CODE_FOLDER.to_owned() } else { folder.trim_matches('/').to_owned() }
    }

    /// `create`: the file from its template in the Code folder, opened at
    /// the template's cursor.
    pub fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        if name.trim().is_empty() {
            return;
        }
        let folder = crate::appearance::settings(cx).code_folder.clone();
        match code_model::create_code_file(&self.vault, &name, self.language, &folder) {
            Ok(created) => {
                self.error = None;
                remember_language(self.language);
                cx.emit(CodePaneEvent::OpenFile { path: created.path, location: Some((created.line, created.character)) });
            }
            Err(error) => self.error = Some(error.message),
        }
        cx.notify();
    }

    pub fn set_for_test(&mut self, name: &str, language: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |state, cx| state.set_value(name.to_owned(), window, cx));
        self.language = language;
    }

    pub fn files_for_test(&self) -> &[String] {
        &self.files
    }

    pub fn error_for_test(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl Render for CodeStart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let family = SharedString::from(crate::code::MONO);
        let folder = Self::folder(cx);
        let creatable: Vec<&'static code_model::CodeLanguage> = code_model::CODE_LANGUAGES.iter().filter(|l| l.creatable).collect();
        let language_name = code_model::language(self.language).name;
        let empty = self.name.read(cx).value().trim().is_empty();
        let _entity = cx.entity();
        let open = |file: &String, cx: &mut Context<Self>| {
            let path = file.clone();
            let name = file.rsplit('/').next().unwrap_or(file).to_owned();
            let parent = file.rsplit_once('/').map(|(p, _)| p.to_owned()).unwrap_or_default();
            let language = code_model::language_of(file).map(|l| l.name).unwrap_or("");
            let hover = c.list_hover;
            div()
                .id(SharedString::from(format!("code-file-{file}")))
                .flex()
                .gap(px(10.))
                .items_baseline()
                .w_full()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(family.clone()).text_size(px(12.5)).child(name))
                // The folder gives way first (basis 0), then the name.
                .child(div().flex_1().min_w_0().text_color(c.document_muted).text_size(px(12.)).overflow_hidden().text_ellipsis().whitespace_nowrap().child(parent))
                .child(div().ml_auto().flex_none().text_color(c.document_muted).text_size(px(11.)).child(language))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(CodePaneEvent::OpenFile { path: path.clone(), location: None })))
        };
        let prefix = format!("{folder}/");
        let (inside, elsewhere): (Vec<&String>, Vec<&String>) = self.files.iter().partition(|f| f.starts_with(&prefix));
        let heading = |icon: Option<&'static str>, text: String| {
            div()
                .flex()
                .gap(px(6.))
                .items_center()
                .mt(px(24.))
                .mb(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::BOLD)
                .text_color(c.document_muted)
                .children(icon.map(|icon| ::ui::Icon::new(icon).size(::ui::IconSize::Sm).color(c.document_muted)))
                .child(text)
        };
        let _label = |text: &'static str| div().text_size(px(12.)).text_color(c.document_muted).child(text);
        let mut page = div()
            .id("code-start")
            .size_full()
            .overflow_y_scroll()
            .bg(c.document)
            .text_color(c.document_foreground)
            .text_size(px(13.))
            .line_height(px(19.5))
            .flex()
            .flex_col()
            .items_center()
            .py(px(32.))
            .px(px(24.));
        let mut column = div().w_full().max_w(px(680.)).flex().flex_col();
        column = column.child(
            div()
                .flex()
                .gap(px(14.))
                .items_center()
                .mb(px(24.))
                .child(::ui::Icon::new("code-xml").size_px(px(28.)).color(c.accent))
                .child(
                    div()
                        .child(div().text_size(px(20.)).line_height(px(30.)).font_weight(FontWeight::BOLD).child("Code"))
                        .child(
                            div()
                                .mt(px(2.))
                                .flex()
                                .flex_wrap()
                                .text_color(c.document_muted)
                                .child("Files are ordinary vault files. New ones go in\u{a0}")
                                .child(
                                    div()
                                        .id("code-folder-link")
                                        .cursor_pointer()
                                        .text_color(c.document_muted)
                                        .child(if folder.is_empty() { "the vault root".to_owned() } else { folder.clone() })
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
                                )
                                .child("."),
                        ),
                ),
        );
        let name_field = ::ui::TextField::new(&self.name).xlarge();
        let selected = creatable.iter().position(|l| l.name == language_name);
        let names: Vec<&'static str> = creatable.iter().map(|l| l.name).collect();
        let ids: Vec<_> = creatable.iter().map(|l| l.id).collect();
        let select = ::ui::Select::new("code-new-language").options(names).selected(selected).xlarge().w(px(120.)).on_change(cx.listener(move |this, index: &usize, _, cx| {
            this.language = ids[*index];
            cx.notify();
        }));
        column = column.child(
            div()
                .flex()
                .gap(px(10.))
                .items_end()
                .child(::ui::Field::new("File name").control(name_field).flex_1().min_w_0())
                .child(::ui::Field::new("Language").control(select))
                .child(::ui::Button::new("code-create").label("Create").icon("file-plus-corner").primary().xlarge().disabled(empty).on_click(cx.listener(|this, _, _, cx| this.create(cx)))),
        );
        if let Some(error) = &self.error {
            column = column.child(::ui::Callout::new(error.clone()).tone(::ui::Tone::Warning).mt(px(10.)));
        }
        column = column.child(heading(Some("folder-open"), if folder.is_empty() { "Vault".into() } else { folder.clone() }));
        if inside.is_empty() {
            column = column.child(div().text_color(c.document_muted).child("No code files here yet."));
        } else {
            for file in &inside {
                column = column.child(open(file, cx));
            }
        }
        if !elsewhere.is_empty() {
            column = column.child(heading(None, "Elsewhere in the vault".into()));
            for file in &elsewhere {
                column = column.child(open(file, cx));
            }
        }
        let muted = c.document_muted;
        column = column.child(
            div().mt(px(28.)).child(
                div()
                    .id("code-settings-link")
                    .flex()
                    .gap(px(6.))
                    .items_center()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(c.hover))
                    .child(::ui::Icon::new("settings-2").size(::ui::IconSize::Sm).color(muted))
                    .child("Code settings and language servers")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
            ),
        );
        page = page.child(column);
        page
    }
}
