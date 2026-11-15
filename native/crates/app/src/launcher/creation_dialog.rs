//! New note options (⇧⌘N, and ⌘N or the launcher's New note when
//! `newNoteMode` is `named`): `src/creation/CreationDialog.tsx`.
//!
//! "Create a note" with the note type (unique, named, and each enabled
//! period), the title (a unique note's optional suffix) or the date, the
//! template (the templates folder's notes, listed on a background thread),
//! the template's prompt fields, the destination, the template preview with
//! the properties the note will start with, and Cancel and Create note. The
//! preview is read on a background thread 120 ms after the inputs settle,
//! and a newer one supersedes it; template errors keep Create disabled.
//! Creating goes through the workspace's `create_note`, which opens the note
//! where the dialog was opened from (a launcher it came from turns into it);
//! cancelling leaves everything as it was.

use crate::workspace::PaneWorkspace;
use ::ui::{InputEvent, InputState};
use gpui_kit::*;
use note_model::creation::properties::with_note_properties;
use note_model::creation::templater::RenderedTemplate;
use note_model::creation::{PeriodKind, moment};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use ui::StyledExt as _;
use vault_ops::creation::{CreateKind, CreateRequest, planned_destination};

actions!(creation_dialog, [CancelCreation, SubmitCreation]);

thread_local! {
    static CURRENT: std::cell::RefCell<Option<WeakEntity<CreationDialog>>> = const { std::cell::RefCell::new(None) };
}

/// The open dialog's view, for verification runs.
pub fn current() -> Option<Entity<CreationDialog>> {
    CURRENT.with(|current| current.borrow().as_ref().and_then(WeakEntity::upgrade))
}

/// Insert template's target: the note pane and its title.
#[derive(Clone)]
pub struct InsertTarget {
    pub pane: String,
    pub title: String,
}

/// Opens the dialog over `window`: New note options, or with `insert`,
/// Insert template (⌥⇧⌘T, `/template`).
pub fn open(
    vault: PathBuf,
    workspace: WeakEntity<PaneWorkspace>,
    from: Option<String>,
    insert: Option<InsertTarget>,
    window: &mut Window,
    cx: &mut App,
) {
    let focus_template = insert.is_some();
    let dialog = cx.new(|cx| CreationDialog::new(vault, workspace, from, insert, window, cx));
    CURRENT.with(|current| *current.borrow_mut() = Some(dialog.downgrade()));
    let view = dialog.clone();
    // The dialog's own keys handle Enter and Escape.
    ui::open_dialog(window, cx, move |_, _| ui::Dialog::new("creation").bare(px(24.)).width(px(560.)).keyboard(false).child(view.clone()));
    // `autoFocus`: the title field, or Insert template's template choice
    // (a menu button; the dialog's own focus holds Enter and Escape).
    if focus_template {
        let handle = dialog.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
    } else {
        let title = dialog.read(cx).title.clone();
        title.update(cx, |state, cx| state.focus(window, cx));
    }
}

pub struct CreationDialog {
    vault: PathBuf,
    workspace: WeakEntity<PaneWorkspace>,
    from: Option<String>,
    kind: CreateKind,
    title: Entity<InputState>,
    day: Entity<InputState>,
    /// The template chosen; `None` uses the kind's configured one.
    chosen: Option<String>,
    /// Insert template's target note, or `None` for New note options.
    insert: Option<InsertTarget>,
    focus_handle: FocusHandle,
    templates: Vec<String>,
    fields: HashMap<String, Entity<InputState>>,
    preview: Option<RenderedTemplate>,
    preview_open: bool,
    loading: bool,
    error: Option<String>,
    pending: bool,
    generation: u64,
    placeholder: &'static str,
    _subscriptions: Vec<Subscription>,
}

impl CreationDialog {
    fn new(
        vault: PathBuf,
        workspace: WeakEntity<PaneWorkspace>,
        from: Option<String>,
        insert: Option<InsertTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = super::creation_settings(cx);
        let kind = match settings.new_note_mode {
            note_model::creation::NewNoteMode::Unique => CreateKind::Unique,
            note_model::creation::NewNoteMode::Named => CreateKind::Named,
        };
        let title = cx.new(|cx| InputState::new(window, cx));
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let day = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD").default_value(today));
        let changed = |this: &mut Self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>| {
            if let InputEvent::Change = event {
                this.refresh_preview(cx);
            }
        };
        let enter = |this: &mut Self, _: &Entity<InputState>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
            if let InputEvent::PressEnter { .. } = event {
                this.submit(window, cx);
            }
        };
        let subscriptions = vec![
            cx.subscribe(&title, changed),
            cx.subscribe(&day, changed),
            cx.subscribe_in(&title, window, enter),
            cx.subscribe_in(&day, window, enter),
        ];
        // The templates folder's notes, read off the UI thread.
        let root = vault.clone();
        let folder = settings.templates_folder.trim_matches('/').to_owned();
        let list = cx.background_executor().spawn(async move {
            vault_ops::listing::scan(&root)
                .into_iter()
                .filter(|entry| !entry.folder && vault_ops::paths::is_markdown(&entry.path))
                .filter(|entry| folder.is_empty() || entry.path.starts_with(&format!("{folder}/")))
                .map(|entry| entry.path)
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let mut templates = list.await;
            templates.sort();
            let _ = this.update(cx, |this, cx| {
                this.templates = templates;
                cx.notify();
            });
        })
        .detach();
        let mut this = CreationDialog {
            vault,
            workspace,
            from,
            kind,
            title,
            day,
            chosen: insert.as_ref().map(|_| String::new()),
            insert,
            focus_handle: cx.focus_handle(),
            templates: Vec::new(),
            fields: HashMap::new(),
            preview: None,
            preview_open: false,
            loading: false,
            error: None,
            pending: false,
            generation: 0,
            placeholder: "",
            _subscriptions: subscriptions,
        };
        this.refresh_preview(cx);
        this
    }

    fn template(&self, cx: &App) -> String {
        if let Some(chosen) = &self.chosen {
            return chosen.clone();
        }
        let settings = super::creation_settings(cx);
        match self.kind {
            CreateKind::Unique => settings.unique_template.clone(),
            CreateKind::Named => settings.default_template.clone(),
            CreateKind::Period(period) => settings.periodic_notes.get(period).template.clone(),
        }
    }

    fn day_text(&self, cx: &App) -> String {
        self.day.read(cx).value().trim().to_owned()
    }

    fn title_text(&self, cx: &App) -> String {
        self.title.read(cx).value().to_string()
    }

    /// The file name the note will have, as the dialog previews it.
    fn filename(&self, cx: &App) -> String {
        if let Some(insert) = &self.insert {
            return insert.title.clone();
        }
        let settings = super::creation_settings(cx);
        let now = chrono::Local::now().naive_local();
        let title = self.title_text(cx);
        match self.kind {
            CreateKind::Unique => {
                let stamp = moment::format(now, &settings.unique_format);
                if title.trim().is_empty() { stamp } else { format!("{stamp} - {}", title.trim()) }
            }
            CreateKind::Named => {
                if title.is_empty() {
                    "Untitled".into()
                } else {
                    title
                }
            }
            CreateKind::Period(period) => {
                let day = note_model::creation::model::parse_day(&self.day_text(cx)).unwrap_or(now.date());
                let date = note_model::creation::model::period_date(period, day);
                let name = moment::format_date(date, &settings.periodic_notes.get(period).format);
                name.rsplit('/').next().unwrap_or(&name).to_owned()
            }
        }
    }

    fn values(&self, cx: &App) -> HashMap<String, String> {
        self.fields
            .iter()
            .map(|(name, state)| (name.clone(), state.read(cx).value().to_string()))
            .filter(|(_, value)| !value.is_empty())
            .collect()
    }

    /// Reads the template preview 120 ms after the last change.
    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.error = None;
        let template = self.template(cx);
        if template.is_empty() {
            self.preview = None;
            self.loading = false;
            cx.notify();
            return;
        }
        self.loading = true;
        let (root, title, values) = (self.vault.clone(), self.filename(cx), self.values(cx));
        let day = match self.kind {
            CreateKind::Period(period) => note_model::creation::model::parse_day(&self.day_text(cx))
                .map(|day| note_model::creation::model::period_date(period, day).format("%Y-%m-%d").to_string()),
            _ => None,
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            if this.update(cx, |this, _| this.generation != generation).unwrap_or(true) {
                return;
            }
            let now = chrono::Local::now().naive_local();
            let result = cx
                .background_executor()
                .spawn(async move { vault_ops::creation::template_preview(&root, &template, &title, &values, day.as_deref(), now) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(preview) => {
                        this.preview = Some(preview);
                        this.error = None;
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_kind(&mut self, kind: CreateKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.chosen = None;
        self.fields.clear();
        self.preview = None;
        self.refresh_preview(cx);
    }

    fn set_template(&mut self, template: String, cx: &mut Context<Self>) {
        self.chosen = Some(template);
        self.fields.clear();
        self.preview = None;
        self.refresh_preview(cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pending {
            CURRENT.with(|current| *current.borrow_mut() = None);
            ui::close_dialog(window, cx);
        }
    }

    /// Sets the inputs, for verification runs.
    pub fn fill_for_test(&mut self, kind: CreateKind, title: &str, template: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_kind(kind, cx);
        self.title.update(cx, |state, cx| state.set_value(title.to_owned(), window, cx));
        if let Some(template) = template {
            self.set_template(template.to_owned(), cx);
        }
    }

    pub fn choose_template_for_test(&mut self, template: &str, cx: &mut Context<Self>) {
        self.set_template(template.to_owned(), cx);
    }

    pub fn open_preview_for_test(&mut self, cx: &mut Context<Self>) {
        self.preview_open = true;
        cx.notify();
    }

    pub fn ready_for_test(&self) -> bool {
        !self.loading && !self.pending
    }

    pub fn error_for_test(&self) -> Option<String> {
        self.error.clone()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.pending || self.error.is_some() {
            return;
        }
        let Some(workspace) = self.workspace.upgrade() else { return };
        if let Some(insert) = self.insert.clone() {
            let Some(preview) = self.preview.clone() else { return };
            match workspace.update(cx, |workspace, cx| workspace.insert_template(&insert.pane, &preview, window, cx)) {
                Ok(()) => self.close(window, cx),
                Err(error) => {
                    self.error = Some(error);
                    cx.notify();
                }
            }
            return;
        }
        self.pending = true;
        cx.notify();
        let request = CreateRequest {
            kind: Some(self.kind),
            title: Some(self.title_text(cx)),
            day: Some(self.day_text(cx)),
            template: Some(self.template(cx)),
            content: None,
            values: self.values(cx),
        };
        let dialog = cx.entity().downgrade();
        let from = self.from.clone();
        let done: crate::workspace::CreationDone = Box::new(move |result, window, cx| {
            let _ = dialog.update(cx, |this, cx| {
                this.pending = false;
                match result {
                    Ok(()) => this.close(window, cx),
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            });
        });
        workspace.update(cx, |workspace, cx| workspace.create_note(request, from, Some(done), window, cx));
    }
}

impl Render for CreationDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        let settings = super::creation_settings(cx);
        let entity = cx.entity().downgrade();
        // Note type.
        let mut kinds = vec![(CreateKind::Unique, "Unique note · Zettel".to_owned()), (CreateKind::Named, "Named note".to_owned())];
        kinds.extend(
            PeriodKind::ALL
                .into_iter()
                .filter(|p| settings.periodic_notes.get(*p).enabled)
                .map(|p| (CreateKind::Period(p), format!("{} note", p.label()))),
        );
        let kind_values: Vec<CreateKind> = kinds.iter().map(|(kind, _)| *kind).collect();
        let kind_select = ui::Select::new("creation-kind")
            .options(kinds.iter().map(|(_, label)| label.clone()))
            .selected(kinds.iter().position(|(kind, _)| *kind == self.kind))
            .w_full()
            .on_change({
                let entity = entity.clone();
                move |index, _, cx| {
                    let _ = entity.update(cx, |this, cx| this.set_kind(kind_values[*index], cx));
                }
            });
        // Template.
        let template = self.template(cx);
        let folder = settings.templates_folder.trim_matches('/').to_owned();
        let short = |path: &str| {
            let path = if folder.is_empty() { path } else { path.strip_prefix(&format!("{folder}/")).unwrap_or(path) };
            path.strip_suffix(".md").unwrap_or(path).to_owned()
        };
        let none = if self.insert.is_some() { "Choose a template…" } else { "No template" };
        let mut options: Vec<(String, String)> = vec![(String::new(), none.into())];
        if !template.is_empty() && !self.templates.contains(&template) {
            options.push((template.clone(), template.clone()));
        }
        options.extend(self.templates.iter().map(|path| (path.clone(), short(path))));
        let template_values: Vec<String> = options.iter().map(|(path, _)| path.clone()).collect();
        let template_select = ui::Select::new("creation-template")
            .options(options.iter().map(|(_, label)| label.clone()))
            .selected(options.iter().position(|(path, _)| *path == template))
            .w_full()
            .on_change({
                let entity = entity.clone();
                move |index, _, cx| {
                    let _ = entity.update(cx, |this, cx| this.set_template(template_values[*index].clone(), cx));
                }
            });
        let periodic = matches!(self.kind, CreateKind::Period(_));
        let now = chrono::Local::now().naive_local();
        let day = self.day_text(cx);
        let title = self.title_text(cx);
        let destination = match (&self.kind, &self.preview) {
            (CreateKind::Named, Some(RenderedTemplate { destination: Some(destination), .. })) => destination.clone(),
            _ => planned_destination(&settings, self.kind, &if periodic { String::new() } else { title.clone() }, Some(&day), now),
        };
        let inserting = self.insert.is_some();
        let mut body = div().flex().flex_col().gap(px(16.)).font_family(ui::FONT).text_style(ui::Type::Body).text_color(c.foreground);
        body = body.child(div().text_style(ui::Type::Heading).child(if inserting { "Insert template" } else { "Create a note" }));
        if !inserting {
            body = body.child(ui::Field::new("Note type").control(kind_select));
        }
        body = if inserting {
            body
        } else if periodic {
            body.child(ui::Field::new("Date").control(ui::TextField::new(&self.day).large()))
        } else {
            let caption = if self.kind == CreateKind::Unique { "Title suffix (optional)" } else { "Note title" };
            let placeholder = if self.kind == CreateKind::Unique { "Leave blank for timestamp only" } else { "What’s on your mind?" };
            if self.placeholder != placeholder {
                self.placeholder = placeholder;
                self.title.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
            }
            body.child(ui::Field::new(caption).control(ui::TextField::new(&self.title).large()))
        };
        body = body.child(ui::Field::new("Template").control(template_select));
        // Prompt fields.
        let fields = self.preview.as_ref().map(|preview| preview.fields.clone()).unwrap_or_default();
        for template_field in fields {
            if !self.fields.contains_key(&template_field.name) {
                let state = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(template_field.options.as_ref().map(|o| o.join(" · ")).unwrap_or_default())
                });
                self._subscriptions.push(cx.subscribe(&state, |this: &mut Self, _, event: &InputEvent, cx| {
                    if let InputEvent::Change = event {
                        this.refresh_preview(cx);
                    }
                }));
                self.fields.insert(template_field.name.clone(), state);
            }
        }
        for template_field in self.preview.as_ref().map(|p| p.fields.clone()).unwrap_or_default() {
            if let Some(state) = self.fields.get(&template_field.name) {
                body = body.child(ui::Field::new(template_field.label.clone()).control(ui::TextField::new(state).large()));
            }
        }
        if !inserting {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_style(ui::Type::Small)
                    .text_color(c.muted_foreground)
                    .child(ui::Icon::new("folder").size(ui::IconSize::Xs))
                    .child(div().min_w_0().child(format!("{}: {destination}", if periodic { "Opens or creates" } else { "Creates" }))),
            );
        }
        if let Some(preview) = &self.preview {
            // Inserting adds only the template; new notes start with the properties.
            let shown = if periodic || inserting {
                preview.content.clone()
            } else {
                with_note_properties(&preview.content, now.date(), Some(settings.periodic_notes.daily()), self.kind == CreateKind::Unique).0
            };
            let open = self.preview_open;
            body = body.child(
                ui::Disclosure::new("creation-preview-toggle", "Template preview").detail("Templater compatible").open(open).on_toggle(
                    cx.listener(|this, open: &bool, _, cx| {
                        this.preview_open = *open;
                        cx.notify();
                    }),
                ),
            );
            if open {
                body = body.child(
                    ui::Card::new()
                        .sunken()
                        .p(px(12.))
                        .max_h(px(200.))
                        .overflow_hidden()
                        .text_style(ui::Type::Small)
                        .font_family(ui::MONO)
                        .child(shown),
                );
            }
        }
        if let Some(error) = &self.error {
            body = body.child(ui::Callout::new(error.clone()).tone(ui::Tone::Warning));
        }
        let label = if self.pending {
            "Creating…"
        } else if self.loading {
            "Loading template…"
        } else if inserting {
            "Insert template"
        } else if periodic {
            "Open note"
        } else {
            "Create note"
        };
        let disabled = self.pending || self.loading || self.error.is_some() || (inserting && self.preview.is_none());
        let cancel = ui::Button::new("creation-cancel")
            .label("Cancel")
            .ghost()
            .disabled(self.pending)
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let create = ui::Button::new("creation-create")
            .label(label)
            .primary()
            .loading(self.pending || self.loading)
            .disabled(disabled && !(self.pending || self.loading))
            .shortcut("↵")
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        body = body.child(div().flex().justify_end().gap(px(8.)).mt(px(8.)).child(cancel).child(create));
        div()
            .key_context("CreationDialog")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &CancelCreation, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &SubmitCreation, window, cx| this.submit(window, cx)))
            .child(body)
    }
}
