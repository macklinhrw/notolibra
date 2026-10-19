//! The Code applet's start page (`CodeStart` in `src/code/CodePane.tsx`,
//! `.code-start` in `code.css`): a new file in the Code folder (a name, which
//! may include subfolders, and a language, whose template it starts from),
//! the code files in that folder, then those elsewhere in the vault.

use super::CodePaneEvent;
use crate::icons;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = crate::appearance::colors(cx).clone();
        let family = SharedString::from(crate::code::MONO);
        let folder = Self::folder(cx);
        let creatable: Vec<&'static code_model::CodeLanguage> = code_model::CODE_LANGUAGES.iter().filter(|l| l.creatable).collect();
        let language_name = code_model::language(self.language).name;
        let empty = self.name.read(cx).value().trim().is_empty();
        let entity = cx.entity();
        let open = |file: &String, cx: &mut Context<Self>| {
            let path = file.clone();
            let name = file.rsplit('/').next().unwrap_or(file).to_owned();
            let parent = file.rsplit_once('/').map(|(p, _)| p.to_owned()).unwrap_or_default();
            let language = code_model::language_of(file).map(|l| l.name).unwrap_or("");
            let hover = c[Var::ListHover];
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
                .child(div().font_family(family.clone()).text_size(px(12.5)).child(name))
                .child(div().text_color(c[Var::NoteMuted]).text_size(px(12.)).overflow_hidden().text_ellipsis().child(parent))
                .child(div().ml_auto().text_color(c[Var::NoteMuted]).text_size(px(11.)).child(language))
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
                .text_color(c[Var::NoteMuted])
                .children(icon.map(|icon| icons::icon(icon, 14., c[Var::NoteMuted])))
                .child(text)
        };
        let label = |text: &'static str| div().text_size(px(12.)).text_color(c[Var::NoteMuted]).child(text);
        let mut page = div()
            .id("code-start")
            .size_full()
            .overflow_y_scroll()
            .bg(c[Var::NoteSurface])
            .text_color(c[Var::NoteText])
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
                .child(icons::icon("code-xml", 28., c[Var::Accent]))
                .child(
                    div()
                        .child(div().text_size(px(20.)).line_height(px(30.)).font_weight(FontWeight::BOLD).child("Code"))
                        .child(
                            div()
                                .mt(px(2.))
                                .flex()
                                .flex_wrap()
                                .text_color(c[Var::NoteMuted])
                                .child("Files are ordinary vault files. New ones go in\u{a0}")
                                .child(
                                    div()
                                        .id("code-folder-link")
                                        .cursor_pointer()
                                        .text_color(c[Var::NoteMuted])
                                        .child(if folder.is_empty() { "the vault root".to_owned() } else { folder.clone() })
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
                                )
                                .child("."),
                        ),
                ),
        );
        // The app's `input` (window background, 6 px corners, 9 × 11 padding)
        // with `:focus-visible`'s 2 px accent outline 2 px outside it.
        let focused = self.name.read(cx).focus_handle(cx).is_focused(window);
        let name_field = div()
            .relative()
            .flex()
            .items_center()
            .h(px(38.))
            .bg(c[Var::Window])
            .border_1()
            .border_color(c[Var::Border])
            .rounded(px(6.))
            .text_color(c[Var::Text])
            .child(Input::new(&self.name).appearance(false).px(px(11.)).text_size(px(13.)))
            .when(focused, |d| {
                d.child(div().absolute().top(px(-5.)).bottom(px(-5.)).left(px(-5.)).right(px(-5.)).border_2().border_color(c[Var::Accent]).rounded(px(10.)))
            });
        let select = Button::new("code-new-language")
            .ghost()
            .h(px(38.))
            .px(px(10.))
            .bg(c[Var::Sidebar])
            .border_1()
            .border_color(c[Var::ControlBorder])
            .rounded(px(8.))
            .text_color(c[Var::Text])
            .text_size(px(13.))
            // Chromium's `<select>`: as wide as its longest option, the arrow at the end.
            .w(px(102.))
            .child(div().w_full().flex().justify_between().items_center().child(language_name).child(icons::icon("chevron-down", icons::NAV, c[Var::Text])))
            .dropdown_menu(move |mut menu, _, _| {
                for language in creatable.clone() {
                    let entity = entity.clone();
                    menu = menu.item(PopupMenuItem::new(language.name).checked(language.name == language_name).on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            this.language = language.id;
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        column = column.child(
            div()
                .flex()
                .gap(px(10.))
                .items_end()
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(label("File name")).child(name_field))
                .child(div().flex().flex_col().gap(px(4.)).child(label("Language")).child(select))
                .child(
                    // `button.primary`, at half opacity while disabled.
                    div()
                        .id("code-create")
                        .flex()
                        .gap(px(6.))
                        .items_center()
                        .h(px(38.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .bg(c.button_background())
                        .text_color(c[Var::AccentInk])
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(empty, |b| b.opacity(0.5))
                        .when(!empty, |b| b.cursor_pointer().hover(|s| s.bg(c.button_hover())).on_click(cx.listener(|this, _, _, cx| this.create(cx))))
                        .child(icons::icon("file-plus-corner", 15., c[Var::AccentInk]))
                        .child("Create"),
                ),
        );
        if let Some(error) = &self.error {
            column = column.child(div().mt(px(10.)).text_size(px(12.)).text_color(c[Var::Warning]).child(error.clone()));
        }
        column = column.child(heading(Some("folder-open"), if folder.is_empty() { "Vault".into() } else { folder.clone() }));
        if inside.is_empty() {
            column = column.child(div().text_color(c[Var::NoteMuted]).child("No code files here yet."));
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
        let muted = c[Var::NoteMuted];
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
                    .hover(move |s| s.bg(c[Var::Hover]))
                    .child(icons::icon("settings-2", 14., muted))
                    .child("Code settings and language servers")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CodePaneEvent::OpenSettings))),
            ),
        );
        page = page.child(column);
        page
    }
}
