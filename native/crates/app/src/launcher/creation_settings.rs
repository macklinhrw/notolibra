//! Settings → Notes & templates (`src/creation/CreationSettings.tsx`): the
//! creation settings as a draft with an explicit Save note settings, and
//! Load Obsidian settings to fill the draft from the vault's Obsidian
//! configuration for review. The Feeds and Piano folders are here; the
//! Books, Chat, Tasks, Pomodoro, Artboard and Library folders are left out
//! (their applets keep the settings file's values).
//!
//! Folder and template fields offer the vault's folders and the templates
//! folder's notes as they're typed (`super::path_picker`), listed on a
//! background thread when the form opens.

use crate::appearance;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use super::path_picker::{self, Picker};
use gpui_kit::component::input::{Enter as InputEnter, Escape as InputEscape, Input, InputEvent, InputState, MoveDown, MoveUp};
use std::cell::RefCell;
use std::rc::Rc;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::creation::model::{dated_path, period_date};
use note_model::creation::{NewNoteMode, PeriodKind, moment};
use note_model::palette::Var;
use note_model::settings::{SettingValue, Settings, set_periodic_notes, set_property};
use std::collections::HashMap;

/// The text fields, by settings key; periods' as `daily.folder` and so on.
const TEXT_KEYS: [&str; 10] = ["inbox", "uniqueFolder", "uniqueFormat", "uniqueTemplate", "defaultTemplate", "feedsFolder", "pianoFolder", "templatesFolder", "templateDateFormat", "templateTimeFormat"];

pub struct CreationSettingsForm {
    draft: Settings,
    inputs: HashMap<String, Entity<InputState>>,
    open: [bool; 5],
    message: String,
    error: Option<String>,
    pending: bool,
    /// The vault's folders and notes, listed off the UI thread.
    folders: Vec<String>,
    notes: Vec<String>,
    picker: Option<Picker>,
    picker_scroll: ScrollHandle,
    entity: Option<WeakEntity<CreationSettingsForm>>,
    /// The field focused at the last render: a change opens or closes the
    /// list (focus events alone miss focus moved while the window is
    /// inactive).
    focused: Option<String>,
    /// Each field's bounds at the last paint, for its list.
    bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    _subscriptions: Vec<Subscription>,
}

/// A draft field's text, for verification runs.
pub fn draft_text_for_test(form: &CreationSettingsForm, key: &str) -> String {
    text_of(&form.draft, key)
}

/// Which list a field offers, if any.
fn picker_kind(key: &str) -> Option<path_picker::Kind> {
    if key.ends_with("emplate") || key.ends_with(".template") {
        Some(path_picker::Kind::Template)
    } else if key == "inbox" || key.ends_with("Folder") || key.ends_with(".folder") {
        Some(path_picker::Kind::Folder)
    } else {
        None
    }
}

/// The form for the open Settings dialog, created on first show.
pub fn form(slot: &mut Option<Entity<CreationSettingsForm>>, window: &mut Window, cx: &mut App) -> Entity<CreationSettingsForm> {
    slot.get_or_insert_with(|| cx.new(|cx| CreationSettingsForm::new(window, cx))).clone()
}

fn text_of(settings: &Settings, key: &str) -> String {
    if let Some(value) = settings.text(key) {
        return value;
    }
    let (kind, field) = key.split_once('.').unwrap_or_default();
    let Some(kind) = PeriodKind::from_id(kind) else { return String::new() };
    let rule = settings.periodic_notes.get(kind);
    match field {
        "folder" => rule.folder.clone(),
        "format" => rule.format.clone(),
        _ => rule.template.clone(),
    }
}

impl CreationSettingsForm {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = super::creation_settings(cx);
        let mut keys: Vec<String> = TEXT_KEYS.iter().map(|k| (*k).to_owned()).collect();
        for kind in PeriodKind::ALL {
            for field in ["folder", "format", "template"] {
                keys.push(format!("{}.{field}", kind.id()));
            }
        }
        let mut inputs = HashMap::new();
        let mut subscriptions = Vec::new();
        for key in keys {
            let placeholder = match key.as_str() {
                "inbox" => "01 Inbox",
                "uniqueFolder" => "Use the named notes folder",
                "feedsFolder" => "Feeds",
                "pianoFolder" => "Piano",
                k if k.ends_with("emplate") || k.ends_with(".template") => "No template",
                k if k.ends_with("Folder") || k.ends_with(".folder") => "Vault root if empty",
                _ => "",
            };
            let value = text_of(&draft, &key);
            let state = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value));
            let changed_key = key.clone();
            subscriptions.push(cx.subscribe(&state, move |this: &mut Self, state, event: &InputEvent, cx| {
                match event {
                    InputEvent::Change => {
                        let value = state.read(cx).value().to_string();
                        this.set_text(&changed_key, value.clone());
                        if picker_kind(&changed_key).is_some() {
                            this.picker = Some(Picker { key: changed_key.clone(), query: value, active: 0 });
                        }
                    }
                    // `onFocus`: the list opens unfiltered.
                    InputEvent::Focus if picker_kind(&changed_key).is_some() => {
                        this.picker = Some(Picker { key: changed_key.clone(), query: String::new(), active: 0 });
                    }
                    InputEvent::Blur if this.picker.as_ref().is_some_and(|p| p.key == changed_key) => this.picker = None,
                    _ => return,
                }
                cx.notify();
            }));
            inputs.insert(key, state);
        }
        // Folders and notes for the lists, off the UI thread.
        if let Some(vault) = appearance::vault(cx).map(|v| v.to_owned()) {
            let list = cx.background_executor().spawn(async move { vault_ops::listing::scan(&vault) });
            cx.spawn(async move |this, cx| {
                let entries = list.await;
                let _ = this.update(cx, |this, cx| {
                    this.folders = entries.iter().filter(|e| e.folder).map(|e| e.path.clone()).collect();
                    this.notes = entries.iter().filter(|e| !e.folder && vault_ops::paths::is_markdown(&e.path)).map(|e| e.path.clone()).collect();
                    cx.notify();
                });
            })
            .detach();
        }
        CreationSettingsForm {
            draft,
            inputs,
            open: [true, false, false, false, false],
            message: String::new(),
            error: None,
            pending: false,
            folders: Vec::new(),
            notes: Vec::new(),
            picker: None,
            picker_scroll: ScrollHandle::new(),
            entity: None,
            focused: None,
            bounds: Rc::default(),
            _subscriptions: subscriptions,
        }
    }

    /// The open list's matches.
    fn matches(&self) -> Option<(path_picker::Kind, Vec<String>)> {
        let picker = self.picker.as_ref()?;
        let kind = picker_kind(&picker.key)?;
        let paths: Vec<String> = match kind {
            path_picker::Kind::Folder => self.folders.clone(),
            path_picker::Kind::Template => {
                let folder = self.draft.templates_folder.trim_matches('/');
                self.notes.iter().filter(|path| folder.is_empty() || path.starts_with(&format!("{folder}/"))).cloned().collect()
            }
        };
        Some((kind, path_picker::matches(&paths, &picker.query)))
    }

    /// Puts a suggestion in its field and closes the list.
    fn choose(&mut self, key: &str, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.inputs.get(key).cloned() {
            state.update(cx, |state, cx| {
                state.set_value(path.clone(), window, cx);
                state.focus(window, cx);
            });
        }
        self.set_text(key, path);
        self.picker = None;
        cx.notify();
    }

    fn move_active(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.matches().map_or(0, |(_, found)| found.len());
        if let Some(picker) = self.picker.as_mut()
            && count > 0
        {
            picker.active = (picker.active as isize + delta).clamp(0, count as isize - 1) as usize;
            self.picker_scroll.scroll_to_item(picker.active);
            cx.notify();
        }
    }

    /// Whether a suggestion list is open (it takes Escape before Settings).
    pub fn picker_open(&self) -> bool {
        self.picker.is_some()
    }

    /// The open list's field and matches, for verification runs.
    pub fn picker_for_test(&self) -> Option<(String, Vec<String>, usize)> {
        let picker = self.picker.as_ref()?;
        Some((picker.key.clone(), self.matches()?.1, picker.active))
    }

    /// Focuses a field, for verification runs.
    pub fn focus_for_test(&self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.inputs.get(key) {
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    fn set_text(&mut self, key: &str, value: String) {
        self.message = "Unsaved note settings".into();
        if let Some((_, field)) = note_model::settings::TEXTS.iter().find(|(name, _)| *name == key) {
            *field(&mut self.draft) = value;
            return;
        }
        let (kind, field) = key.split_once('.').unwrap_or_default();
        if let Some(kind) = PeriodKind::from_id(kind) {
            let rule = self.draft.periodic_notes.get_mut(kind);
            match field {
                "folder" => rule.folder = value,
                "format" => rule.format = value,
                _ => rule.template = value,
            }
        }
    }

    /// Puts `settings` in the draft and the fields (Load Obsidian settings).
    fn load(&mut self, settings: Settings, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = settings;
        for (key, state) in &self.inputs {
            let value = text_of(&self.draft, key);
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }

    /// Types into a field, for verification runs.
    pub fn set_text_for_test(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.inputs.get(key) {
            state.update(cx, |state, cx| state.set_value(value.to_owned(), window, cx));
        }
        self.set_text(key, value.to_owned());
    }

    /// Save note settings: every creation key, as the Electron form saves
    /// its section, in one write.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.pending = true;
        self.error = None;
        let draft = self.draft.clone();
        if draft.inbox.contains(['\n', '\r']) {
            self.error = Some("Use one folder path.".into());
            self.pending = false;
            return;
        }
        let result = appearance::save_with(
            |old| {
                let mut text = set_property(old, "newNoteMode", &SettingValue::Id(draft.new_note_mode.id()))?;
                for key in TEXT_KEYS {
                    text = set_property(&text, key, &SettingValue::Text(draft.text(key).unwrap_or_default()))?;
                }
                set_periodic_notes(&text, &draft.periodic_notes)
            },
            cx,
        );
        self.pending = false;
        match result {
            Ok(()) => self.message = "Note settings saved".into(),
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn load_obsidian(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = appearance::vault(cx).map(|v| v.to_owned()) else { return };
        self.pending = true;
        let task = cx.background_executor().spawn(async move {
            let found = [".obsidian/app.json", ".obsidian/zk-prefixer.json", ".obsidian/daily-notes.json", ".obsidian/templates.json", ".obsidian/plugins/templater-obsidian/data.json", ".obsidian/plugins/periodic-notes/data.json"]
                .iter()
                .any(|file| vault.join(file).is_file());
            (found, vault_ops::creation::inherited_settings(&vault))
        });
        let window = cx.windows().first().copied();
        cx.spawn(async move |this, cx| {
            let (found, inherited) = task.await;
            let Some(window) = window else { return };
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.pending = false;
                    if found {
                        let mut draft = this.draft.clone();
                        draft.new_note_mode = inherited.new_note_mode;
                        for key in TEXT_KEYS {
                            if let (Some((_, field)), Some(value)) = (note_model::settings::TEXTS.iter().find(|(n, _)| *n == key), inherited.text(key)) {
                                *field(&mut draft) = value;
                            }
                        }
                        draft.periodic_notes = inherited.periodic_notes.clone();
                        this.load(draft, window, cx);
                        this.message = "Obsidian values loaded. Review them, then save.".into();
                    } else {
                        this.message = "No Obsidian settings found.".into();
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}

struct Pal {
    window: Hsla,
    border: Hsla,
    control_border: Hsla,
    text: Hsla,
    muted: Hsla,
    accent: Hsla,
    warning: Hsla,
    hover: Hsla,
    hover_text: Hsla,
    primary: Hsla,
    primary_hover: Hsla,
    ink: Hsla,
}

impl Render for CreationSettingsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.inputs.iter().find(|(key, state)| picker_kind(key).is_some() && state.read(cx).focus_handle(cx).is_focused(window)).map(|(key, _)| key.clone());
        if focused != self.focused {
            self.picker = focused.clone().map(|key| Picker { key, query: String::new(), active: 0 });
            self.focused = focused;
        }
        let c = appearance::colors(cx);
        let pal = Pal {
            window: c[Var::Window],
            border: c[Var::Border],
            control_border: c[Var::ControlBorder],
            text: c[Var::Text],
            muted: c[Var::Muted],
            accent: c[Var::Accent],
            warning: c[Var::Warning],
            hover: c[Var::Hover],
            hover_text: c[Var::HoverText],
            primary: c.button_background(),
            primary_hover: c.button_hover(),
            ink: c[Var::AccentInk],
        };
        let now = chrono::Local::now().naive_local();
        let help = |text: &'static str| div().text_size(px(12.)).line_height(px(18.)).text_color(pal.muted).child(text);
        let heading = |text: &'static str| div().mt(px(24.)).mb(px(14.)).text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(pal.text).child(text);
        let open_key = self.picker.as_ref().map(|p| p.key.clone());
        self.entity = Some(cx.entity().downgrade());
        let field = |this: &Self, key: &str| {
            let bounds = this.bounds.clone();
            let recorded = key.to_owned();
            let open = open_key.as_deref() == Some(key);
            let entity = this.entity.clone().expect("set at the start of render");
            let mut field = div()
                .relative()
                .flex()
                .items_center()
                .h(px(36.))
                .bg(pal.window)
                .border_1()
                .border_color(pal.border)
                .rounded(px(6.))
                .text_color(pal.text)
                .child(Input::new(&this.inputs[key]).appearance(false).px(px(11.)).text_size(px(13.)))
                .child(canvas(move |b, _, _| { bounds.borrow_mut().insert(recorded.clone(), b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full());
            if open {
                // The list's keys, before the field's own (Escape closes the
                // list, not Settings).
                let (down, up, enter, escape) = (entity.clone(), entity.clone(), entity.clone(), entity);
                let key = key.to_owned();
                field = field
                    .capture_action(move |_: &MoveDown, _, cx| {
                        cx.stop_propagation();
                        let _ = down.update(cx, |this, cx| this.move_active(1, cx));
                    })
                    .capture_action(move |_: &MoveUp, _, cx| {
                        cx.stop_propagation();
                        let _ = up.update(cx, |this, cx| this.move_active(-1, cx));
                    })
                    .capture_action(move |_: &InputEnter, window, cx| {
                        cx.stop_propagation();
                        let key = key.clone();
                        let _ = enter.update(cx, |this, cx| {
                            let chosen = this.matches().and_then(|(_, found)| found.get(this.picker.as_ref()?.active).cloned());
                            match chosen {
                                Some(path) => this.choose(&key, path, window, cx),
                                None => {
                                    this.picker = None;
                                    cx.notify();
                                }
                            }
                        });
                    })
                    .capture_action(move |_: &InputEscape, _, cx| {
                        cx.stop_propagation();
                        let _ = escape.update(cx, |this, cx| {
                            this.picker = None;
                            cx.notify();
                        });
                    });
            }
            field
        };
        let labelled = |caption: String, control: AnyElement, note: Option<String>| {
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .my(px(14.))
                .text_size(px(13.))
                .text_color(pal.muted)
                .child(caption)
                .child(control)
                .children(note.map(|note| div().text_size(px(12.)).text_color(pal.muted).child(note)))
        };
        let entity = cx.entity().downgrade();
        let mode = self.draft.new_note_mode;
        // `.setting-control select`'s 175px.
        let mode_select = Button::new("creation-mode")
            .ghost()
            .w(px(175.))
            .h(px(33.))
            .pl(px(11.))
            .pr(px(6.))
            .bg(pal.window)
            .border_1()
            .border_color(pal.control_border)
            .rounded(px(6.))
            .text_color(pal.text)
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(if mode == NewNoteMode::Unique { "Unique note · timestamped Zettel" } else { "Named note · ask for a title" }))
                    .child(crate::icons::icon("chevron-down", crate::icons::NAV, pal.text)),
            )
            .dropdown_menu(move |menu, _, _| {
                let (unique, named) = (entity.clone(), entity.clone());
                menu.item(PopupMenuItem::new("Unique note · timestamped Zettel").checked(mode == NewNoteMode::Unique).on_click(move |_, _, cx| {
                    let _ = unique.update(cx, |this, cx| {
                        this.draft.new_note_mode = NewNoteMode::Unique;
                        this.message = "Unsaved note settings".into();
                        cx.notify();
                    });
                }))
                .item(PopupMenuItem::new("Named note · ask for a title").checked(mode == NewNoteMode::Named).on_click(move |_, _, cx| {
                    let _ = named.update(cx, |this, cx| {
                        this.draft.new_note_mode = NewNoteMode::Named;
                        this.message = "Unsaved note settings".into();
                        cx.notify();
                    });
                }))
            });
        let mut body = div().flex().flex_col().w_full().min_w_0();
        body = body.child(help("Existing Obsidian creation settings supply defaults until you save your own. Templates remain ordinary Markdown files in your vault."));
        body = body.child(heading("New notes"));
        body = body.child(labelled("Default new-note action".into(), mode_select.into_any_element(), None));
        body = body.child(labelled("Named notes and missing links folder".into(), field(self, "inbox").into_any_element(), None));
        body = body.child(labelled("Unique notes folder".into(), field(self, "uniqueFolder").into_any_element(), None));
        let preview = format!("Preview: {}.md · duplicates receive a numeric suffix.", moment::format(now, &self.draft.unique_format));
        body = body.child(labelled("Unique filename format".into(), field(self, "uniqueFormat").into_any_element(), Some(preview)));
        body = body.child(labelled("Unique note template".into(), field(self, "uniqueTemplate").into_any_element(), None));
        body = body.child(labelled("Named note template".into(), field(self, "defaultTemplate").into_any_element(), None));
        body = body.child(heading("Feeds"));
        body = body.child(labelled("Feeds folder".into(), field(self, "feedsFolder").into_any_element(), None));
        body = body.child(help("The Feeds applet keeps your subscriptions here in Subscriptions.md, and each article you save goes in a folder named after its feed."));
        body = body.child(heading("Piano"));
        body = body.child(labelled("Piano folder".into(), field(self, "pianoFolder").into_any_element(), None));
        body = body.child(help("Each recording from the Piano applet is a note here, such as 2026-10-12 14.03 Recording.md, with what you played as a plain-text note list."));
        body = body.child(heading("Templater compatibility"));
        body = body.child(labelled("Templates folder".into(), field(self, "templatesFolder").into_any_element(), None));
        body = body.child(
            div()
                .flex()
                .gap(px(12.))
                .child(div().flex_1().min_w_0().child(labelled("Template date format".into(), field(self, "templateDateFormat").into_any_element(), None)))
                .child(div().flex_1().min_w_0().child(labelled("Template time format".into(), field(self, "templateTimeFormat").into_any_element(), None))),
        );
        body = body.child(help("Templater compatibility supports {{title}}, {{date}}, {{time}}, Moment date formats, and common Templater title/date/cursor expressions, prompts, and static moves. Unsupported scripts are reported before writing; arbitrary JavaScript is not executed."));
        body = body.child(heading("Daily notes & reviews"));
        for (index, kind) in PeriodKind::ALL.into_iter().enumerate() {
            let rule = self.draft.periodic_notes.get(kind).clone();
            let open = self.open[index];
            let name = kind.id();
            let summary = div()
                .id(SharedString::from(format!("creation-period-{name}")))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(pal.text)
                .child(crate::icons::icon(if open { "chevron-down" } else { "chevron-right" }, crate::icons::NAV, pal.text))
                .child(div().flex_1().child(format!("{} notes", kind.label())))
                .child(div().text_size(px(12.)).text_color(pal.muted).child(if rule.enabled { "Enabled" } else { "Disabled" }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open[index] = !this.open[index];
                    cx.notify();
                }));
            let mut section = div().border_t_1().border_color(pal.border).py(px(14.)).child(summary);
            if open {
                let check = div()
                    .id(SharedString::from(format!("creation-enable-{name}")))
                    .mt(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(pal.text)
                    .child(
                        div()
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(if rule.enabled { pal.accent } else { pal.control_border })
                            .when(rule.enabled, |this| this.bg(pal.accent).child(crate::icons::icon("check", 12., pal.ink))),
                    )
                    .child(format!("Enable {name} notes"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let rule = this.draft.periodic_notes.get_mut(kind);
                        rule.enabled = !rule.enabled;
                        this.message = "Unsaved note settings".into();
                        cx.notify();
                    }));
                let path = dated_path(&rule, period_date(kind, now.date()));
                section = section
                    .child(check)
                    .child(labelled(format!("{name} folder"), field(self, &format!("{name}.folder")).into_any_element(), None))
                    .child(labelled(format!("{name} filename format"), field(self, &format!("{name}.format")).into_any_element(), Some(path)))
                    .child(labelled(format!("{name} template"), field(self, &format!("{name}.template")).into_any_element(), None));
            }
            body = body.child(section);
        }
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .px(px(10.))
                .py(px(7.))
                .rounded(px(6.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .cursor_pointer()
                .when(primary, |this| this.bg(pal.primary).text_color(pal.ink).font_weight(FontWeight::SEMIBOLD).hover(move |s| s.bg(pal.primary_hover).text_color(pal.ink)))
                .when(!primary, |this| this.border_1().border_color(pal.control_border).text_color(pal.text).hover(move |s| s.bg(pal.hover).text_color(pal.hover_text)))
                .child(label)
        };
        body = body.child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap(px(12.))
                .mt(px(20.))
                .child(button("creation-load-obsidian", "Load Obsidian settings", false).on_click(cx.listener(|this, _, _, cx| this.load_obsidian(cx))))
                .child(button("creation-save", "Save note settings", true).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
        );
        if let Some(error) = &self.error {
            body = body.child(div().mt(px(12.)).text_size(px(12.)).text_color(pal.warning).child(error.clone()));
        }
        let list = self.picker.clone().and_then(|picker| {
            let (kind, found) = self.matches()?;
            let bounds = self.bounds.borrow().get(&picker.key).copied()?;
            let (choose, hover) = (cx.entity().downgrade(), cx.entity().downgrade());
            let key = picker.key.clone();
            Some(path_picker::list(
                kind,
                &found,
                picker.active,
                bounds,
                &self.picker_scroll,
                move |path, window, cx| {
                    let _ = choose.update(cx, |this, cx| this.choose(&key, path, window, cx));
                },
                move |index, cx| {
                    let _ = hover.update(cx, |this, cx| {
                        if let Some(picker) = this.picker.as_mut()
                            && picker.active != index
                        {
                            picker.active = index;
                            cx.notify();
                        }
                    });
                },
                window.viewport_size().height,
                cx,
            ))
        });
        body.child(div().mt(px(8.)).text_size(px(12.)).text_color(pal.muted).child(if self.pending { "Saving…".to_owned() } else { self.message.clone() }))
            .children(list)
    }
}
