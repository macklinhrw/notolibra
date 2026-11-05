//! The composer's model dropup and traits (`src/chat/ModelControls.tsx`,
//! `ProviderIcon.tsx`, `chat.css`; after T3 Code's ProviderModelPicker,
//! ModelPickerSidebar, ModelListRow and TraitsPicker, upstream 5cc99e1,
//! MIT): a rail of providers (and favourites) beside a searchable model
//! list, the provider's mark in the composer, the traits trigger, and the
//! provider's status notice.
//!
//! The picker is a view of its own, so its search field's caret and edits
//! don't redraw the chat (`ui::TextInput`). It tells the pane what was chosen
//! through [`PickerEvent`]; a chat with messages keeps its provider, so the
//! other provider's models are shown but can't be chosen.

use super::ChatHub;
use chat_model::models::{Trait, TraitKind};
use chat_model::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use ::ui::menu::ContextMenuExt as _;
use note_model::palette::Var;
use std::path::Path;


/// A provider's colour: Claude's orange (#d97757), Codex in `color` (the
/// text's, as T3 draws it).
pub fn provider_color(provider: ProviderId, color: Hsla) -> Hsla {
    match provider {
        ProviderId::Claude => rgb(0xd97757).into(),
        ProviderId::Codex => color,
    }
}

/// A provider's mark at `size` px, in [`provider_color`].
pub fn provider_icon(provider: ProviderId, size: f32, color: Hsla) -> Svg {
    let color = provider_color(provider, color);
    svg().path(SharedString::from(format!("provider-icons/{}.svg", provider.key()))).size(px(size)).flex_none().text_color(color)
}

/// The composer's model trigger: the provider's mark, the model and a
/// chevron, as a `ui::ComposerControl` (T3 Code's at 67eebaca2). `compact`
/// (very narrow panes) leaves the mark alone, the model in its tooltip.
pub fn trigger(provider: ProviderId, label: String, size: ::ui::Size, compact: bool, open: bool, cx: &App) -> ::ui::ComposerControl {
    let c = ::ui::colors(cx);
    let mark = if size == ::ui::Size::Md { 16. } else { 14. };
    let control = ::ui::ComposerControl::new("chat-model").with_size(size).open(open).leading(provider_icon(provider, mark, c.foreground));
    if compact { control } else { control.label(label).label_max(px(160.)).chevron() }
}

/// The traits trigger: the chosen values joined by dots, a bolt for fast
/// mode; the sliders when the model has no traits.
pub fn traits_trigger(traits: &[Trait], size: ::ui::Size, open: bool, cx: &App) -> ::ui::ComposerControl {
    let c = ::ui::colors(cx);
    let label = chat_model::models::traits_label(traits);
    let fast = traits.iter().any(|t| t.kind == TraitKind::Fast && t.value == "on");
    let control = ::ui::ComposerControl::new("chat-settings").with_size(size).open(open);
    if label.is_empty() && !fast {
        return control.icon("sliders-horizontal");
    }
    let bolt = if size == ::ui::Size::Md { 14. } else { 12. };
    // The effort as rising bars (T3's `EffortGlyph`), beside its name.
    let bars = traits.iter().find(|t| t.kind == TraitKind::Effort && t.options.len() > 1).and_then(|t| t.options.iter().position(|o| o.id == t.value).map(|at| ::ui::EffortBars::new(at + 1, t.options.len()).color(c.muted_foreground)));
    control
        .when(fast, |d| d.leading(::ui::Icon::filled("zap").size_px(px(bolt)).color(c.warning)))
        .when_some(bars, |d, bars| d.leading(bars))
        .label(if label.is_empty() { "Settings".to_owned() } else { label })
        .label_max(px(140.))
        .chevron()
}

/// The traits menu's choices (a heading per trait, then its choices, the
/// chosen one checked) as `ui` menu rows, for a popover outside the
/// composer (Settings → Text generation's effort). `pick` gets the change;
/// each choice's bounds go to `drawn` by its id, for verification runs.
pub fn trait_rows(prefix: &'static str, traits: &[Trait], drawn: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>, cx: &App, pick: impl Fn(SettingsPatch, &mut Window, &mut App) + Clone + 'static) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for (at, t) in traits.iter().enumerate() {
        rows.push(::ui::menu_label(t.label, cx).into_any_element());
        for (index, choice) in t.options.iter().enumerate() {
            let (patch, pick) = (t.patch(&choice.id), pick.clone());
            let row = ::ui::MenuRow::new((prefix, at * 100 + index), choice.label.clone()).checked(t.value == choice.id).on_click(move |_, window, cx| pick(patch.clone(), window, cx));
            let row = match &choice.description {
                Some(description) => row.description(description.clone()).into_any_element(),
                None => row.into_any_element(),
            };
            let (drawn, id) = (drawn.clone(), choice.id.clone());
            rows.push(div().relative().child(row).child(canvas(move |b, _, _| { drawn.borrow_mut().insert(id.clone(), b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full()).into_any_element());
        }
    }
    rows
}

/// What the chat's provider needs from the user, above the composer: not
/// installed, signed out, unavailable, or (quietly) a CLI outside the tested range.
/// Not ready (and not being checked), it has "Check again", which probes the
/// provider at once (T3 Code `e27e12d9b`'s Refresh on provider banners);
/// before, only opening the `/` menu checked again.
pub fn provider_notice(provider: ProviderId, status: &ProviderStatus, hub: &Entity<ChatHub>, cx: &App) -> Option<::ui::Banner> {
    let c = *::ui::colors(cx);
    let name = provider.name();
    let id = SharedString::from(format!("chat-provider-{}", provider.key()));
    let (title, body) = match (status.state, provider) {
        (ProviderState::Ready, _) => {
            // A ready provider's quiet note (a CLI outside the tested range).
            let message = status.message.clone()?;
            return Some(::ui::Banner::new(id).icon(::ui::Icon::new("info").size_px(px(12.)).color(c.muted_foreground)).content(div().py(px(3.)).min_w_0().text_color(c.muted_foreground).child(message)));
        }
        (ProviderState::Checking, ProviderId::Codex) => ("Checking Codex…".to_owned(), "Looking for the Codex CLI on this computer.".to_owned()),
        (ProviderState::Checking, ProviderId::Claude) => ("Checking Claude Code…".to_owned(), "Looking for Claude Code on this computer.".to_owned()),
        (ProviderState::Missing, ProviderId::Codex) => ("Codex isn’t installed".to_owned(), "Chat uses the Codex CLI on this computer. Install it (for example `npm install -g @openai/codex`), then check again.".to_owned()),
        (ProviderState::Missing, ProviderId::Claude) => ("Claude Code isn’t installed".to_owned(), "Chat uses Claude Code on this computer. Install it (for example `npm install -g @anthropic-ai/claude-code`), then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Codex) => ("Sign in to Codex".to_owned(), "Run `codex login` in a terminal, then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Claude) => ("Sign in to Claude Code".to_owned(), "Run `claude` in a terminal and sign in, then check again.".to_owned()),
        (ProviderState::Error, _) => (format!("{name} is unavailable"), status.message.clone().unwrap_or_else(|| format!("{name} did not respond."))),
    };
    // T3's provider banner (`ComposerBanner` with Refresh, `e27e12d9b`): on
    // the composer, the provider's mark, a medium title over the reason.
    let checking = status.state == ProviderState::Checking;
    let mut banner = ::ui::Banner::new(id)
        .tone(if checking { ::ui::Tone::Neutral } else { ::ui::Tone::Warning })
        .spacious()
        .icon(provider_icon(provider, 14., c.foreground))
        .content(div().flex().flex_col().gap(px(2.)).min_w_0().child(div().font_weight(::ui::tokens::CONTROL_WEIGHT).text_color(c.foreground).child(title)).child(div().text_color(c.muted_foreground).child(body)));
    if !checking {
        let hub = hub.clone();
        banner = banner.action(::ui::Button::new(SharedString::from(format!("chat-provider-check-{}", provider.key()))).icon("refresh-cw").label("Check again").ghost().xsmall().on_click(move |_, _, cx| check_again(&hub, provider, cx)));
    }
    Some(banner)
}

/// "Check again": the provider shows as being checked, and is probed now.
pub fn check_again(hub: &Entity<ChatHub>, provider: ProviderId, cx: &mut App) {
    hub.update(cx, |hub, cx| {
        let checking = ProviderStatus::checking();
        match provider {
            ProviderId::Codex => hub.service.codex = checking,
            ProviderId::Claude => hub.service.claude = checking,
        }
        hub.service.probe_provider(provider);
        cx.notify();
    });
    cx.refresh_windows();
}

// ---- the dropup ----

#[derive(Clone, Debug, PartialEq)]
pub enum PickerEvent {
    /// A model was chosen (the chat starts its traits over at its defaults).
    Choose(ProviderId, String),
    /// Closed without a choice (Escape).
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Favorites,
    Provider(ProviderId),
}

fn favorite_key(provider: ProviderId, id: &str) -> String {
    format!("{}:{id}", provider.key())
}

gpui_kit::actions!(chat_model_picker, [PickModel1, PickModel2, PickModel3, PickModel4, PickModel5, PickModel6, PickModel7, PickModel8, PickModel9]);

/// Models hidden from the picker and the order chosen, by `provider:id`
/// (`<chat store>/chat-model-prefs.json`; T3's `providerModelPreferences`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ModelPrefs {
    #[serde(default)]
    pub hidden: Vec<String>,
    #[serde(default)]
    pub order: Vec<String>,
}

impl ModelPrefs {
    fn file() -> std::path::PathBuf {
        super::store_root().join("chat-model-prefs.json")
    }

    pub fn read() -> ModelPrefs {
        std::fs::read(Self::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write(&self) {
        let file = Self::file();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(file, serde_json::to_vec_pretty(self).unwrap_or_default());
    }

    /// A provider's models in the order chosen; those never moved keep theirs, after.
    pub fn arrange(&self, provider: ProviderId, models: &[ModelOption]) -> Vec<ModelOption> {
        let rank = |m: &ModelOption| self.order.iter().position(|k| *k == favorite_key(provider, &m.id)).unwrap_or(usize::MAX);
        let mut list = models.to_vec();
        list.sort_by_key(|m| rank(m));
        list
    }
}

/// Favourites are a device convenience (Electron kept them in
/// localStorage): a list in the chat store's folder.
fn favorites_file() -> std::path::PathBuf {
    super::store_root().join("chat-favorite-models.json")
}

fn read_favorites() -> Vec<String> {
    std::fs::read(favorites_file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// A provider and model (`None`: the provider's default), kept as JSON
/// beside the favourites.
#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
struct ModelChoice {
    provider: ProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

fn read_choice(name: &str) -> Option<(ProviderId, Option<String>)> {
    let bytes = std::fs::read(super::store_root().join(name)).ok()?;
    serde_json::from_slice::<ModelChoice>(&bytes).ok().map(|c| (c.provider, c.model))
}

fn write_choice(name: &str, choice: Option<(ProviderId, Option<String>)>) {
    let file = super::store_root().join(name);
    let written = match choice {
        Some((provider, model)) => {
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
            std::fs::write(&file, serde_json::to_vec(&ModelChoice { provider, model }).unwrap_or_default())
        }
        None => std::fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(error) = written {
        log::warn!("chat: could not save {name}: {error}");
    }
}

const LAST_MODEL: &str = "chat-last-model.json";
const NEW_CHAT_MODEL: &str = "chat-new-chat-model.json";

/// Remembers the model last chosen or sent with, for Automatic.
pub fn remember_model(settings: &ChatSettings) {
    let last = (settings.provider(), settings.model.clone());
    if read_choice(LAST_MODEL).as_ref() != Some(&last) {
        write_choice(LAST_MODEL, Some(last));
    }
}

/// Settings → Chat, "Model for new chats" (T3 Code's New threads → Model,
/// `defaultModelSelection`): a fixed model, or `None` for Automatic.
pub fn new_chat_setting() -> Option<(ProviderId, Option<String>)> {
    read_choice(NEW_CHAT_MODEL)
}

pub fn set_new_chat_setting(choice: Option<(ProviderId, String)>) {
    write_choice(NEW_CHAT_MODEL, choice.map(|(provider, model)| (provider, Some(model))));
}

/// The provider and model a new chat starts on: the setting's, else
/// (Automatic) the last used, else Claude's default.
pub fn new_chat_model() -> (ProviderId, Option<String>) {
    new_chat_setting().or_else(|| read_choice(LAST_MODEL)).unwrap_or((ProviderId::Claude, None))
}

const NEW_CHAT_MODE: &str = "chat-new-chat-mode.json";

/// Settings → Chat, "Permissions for new chats" (Macklin, October 21,
/// 2026: "i should be able to set the default permission level, i.e., to
/// full access, in settings then new chats will always use it"): the mode
/// every new chat starts in, app-wide like the model, `"approval-required"`
/// (Ask first) unless set.
/// Read once per file: the composer's permissions chip asks every frame.
static NEW_CHAT_MODE_READ: std::sync::Mutex<Option<(std::path::PathBuf, RuntimeMode)>> = std::sync::Mutex::new(None);

pub fn new_chat_mode() -> RuntimeMode {
    let file = super::store_root().join(NEW_CHAT_MODE);
    let mut read = NEW_CHAT_MODE_READ.lock().unwrap();
    if let Some((path, mode)) = read.as_ref().filter(|(path, _)| *path == file) {
        let _ = path;
        return *mode;
    }
    let mode = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    *read = Some((file, mode));
    mode
}

pub fn set_new_chat_mode(mode: RuntimeMode) {
    let file = super::store_root().join(NEW_CHAT_MODE);
    *NEW_CHAT_MODE_READ.lock().unwrap() = Some((file.clone(), mode));
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    if let Err(error) = std::fs::write(&file, serde_json::to_vec(&mode).unwrap_or_default()) {
        log::warn!("chat: could not save {NEW_CHAT_MODE}: {error}");
    }
}

// ---- Settings → Text generation ----

pub use crate::text_models::TextFeature;

/// The saved choice: `None` is the default (Text: the cheap model of the
/// provider new chats start on; Suggestions: the same as Text).
pub fn text_model_setting(feature: TextFeature) -> Option<text_generation::TextModel> {
    let bytes = std::fs::read(super::store_root().join(feature.file())).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Saves `choice` (`None`: back to the default; the reset action).
pub fn set_text_model_setting(feature: TextFeature, choice: Option<text_generation::TextModel>) {
    let file = super::store_root().join(feature.file());
    let written = match &choice {
        Some(choice) => std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|_| std::fs::write(&file, serde_json::to_vec(choice).unwrap_or_default())),
        None => std::fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(error) = written {
        log::warn!("chat: could not save {}: {error}", feature.file());
    }
}

/// The choice before availability is checked: the saved one, else the default.
pub fn text_model_choice(feature: TextFeature) -> text_generation::TextModel {
    match feature {
        TextFeature::Suggestions => text_model_setting(TextFeature::Suggestions).unwrap_or_else(|| text_model_choice(TextFeature::Text)),
        TextFeature::Text => text_model_setting(TextFeature::Text).unwrap_or_else(|| text_generation::TextModel::default_for(new_chat_model().0)),
    }
}

/// The model `feature` runs on now: its choice, or an available provider's
/// cheap model when the chosen provider isn't installed or signed in
/// (`text_generation::resolve`, T3's `resolveAppModelSelectionState`).
/// Availability is the open chat hub's; with none open, the choice stands.
pub fn text_model(feature: TextFeature, cx: &App) -> text_generation::TextModel {
    let choice = text_model_choice(feature);
    let hub = crate::appearance::vault(cx).and_then(|vault| super::open_hub(vault, cx));
    match hub {
        Some(hub) => {
            let service = &hub.read(cx).service;
            text_generation::resolve(Some(&choice), choice.provider, |p| service.status(p).state)
        }
        None => choice,
    }
}

/// The setting's choices for the current vault's providers: Automatic, then
/// each provider's models, labelled "Opus 5.5 · Claude".
pub fn new_chat_choices(cx: &mut App) -> Vec<(Option<(ProviderId, String)>, String)> {
    let mut choices = vec![(None, "Automatic".to_owned())];
    if let Some(hub) = crate::appearance::vault(cx).map(Path::to_owned).and_then(|vault| super::hub(&vault, cx)) {
        let service = &hub.read(cx).service;
        for provider in [ProviderId::Claude, ProviderId::Codex] {
            choices.extend(service.status(provider).models.iter().map(|m| (Some((provider, m.id.clone())), format!("{} · {}", m.label, provider.name()))));
        }
    }
    if let Some((provider, Some(model))) = new_chat_setting()
        && !choices.iter().any(|(c, _)| c.as_ref() == Some(&(provider, model.clone())))
    {
        choices.push((Some((provider, model.clone())), format!("{model} · {}", provider.name())));
    }
    choices
}

pub struct ModelPicker {
    hub: Entity<ChatHub>,
    search: Entity<ui::TextInput>,
    open: bool,
    query: String,
    section: Section,
    highlight: usize,
    favorites: Vec<String>,
    /// Hidden models and the order chosen (`ModelPrefs`, T3's `providerModelPreferences`).
    prefs: ModelPrefs,
    /// The chat's provider and model, and whether its provider is fixed.
    provider: ProviderId,
    model: Option<String>,
    locked: bool,
    /// ⌘1–9 while open, before the workspace's keys take them (`jump`).
    _keys: Subscription,
}

impl EventEmitter<PickerEvent> for ModelPicker {}

impl ModelPicker {
    pub fn new(hub: Entity<ChatHub>, window: &mut Window, cx: &mut Context<Self>) -> ModelPicker {
        let weak = cx.entity().downgrade();
        let search = cx.new(|cx| {
            let changed = weak.clone();
            let mut field = ui::TextInput::sized("Search models...", "", 13., window, cx, move |text, _, cx| {
                let _ = changed.update(cx, |this, cx| {
                    this.query = text;
                    this.highlight = 0;
                    cx.notify();
                });
            });
            let keys = weak.clone();
            field.on_key(move |key, _, cx| keys.update(cx, |this, cx| this.key(key, cx)).unwrap_or(false));
            field.set_color(::ui::colors(cx).document_foreground);
            field
        });
        ModelPicker { hub, search, open: false, query: String::new(), section: Section::Provider(ProviderId::Codex), highlight: 0, favorites: read_favorites(), prefs: ModelPrefs::read(), provider: ProviderId::Codex, model: None, locked: false, _keys: {
            let picker = cx.entity().downgrade();
            cx.intercept_keystrokes(move |event, _, cx| {
                let k = &event.keystroke;
                let Some(digit) = k.key.parse::<usize>().ok().filter(|d| (1..=9).contains(d)) else { return };
                if !k.modifiers.platform || k.modifiers.alt || k.modifiers.shift || k.modifiers.control {
                    return;
                }
                let _ = picker.update(cx, |this, cx| {
                    if this.open {
                        this.jump(digit - 1, cx);
                        cx.stop_propagation();
                    }
                });
            })
        } }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens on the chat's provider with its model highlighted.
    pub fn open(&mut self, provider: ProviderId, model: Option<String>, locked: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.provider = provider;
        self.model = model;
        self.locked = locked;
        self.section = Section::Provider(provider);
        self.query.clear();
        self.search.update(cx, |field, cx| field.set_text("", window, cx));
        let rows = self.rows(cx);
        self.highlight = rows.iter().position(|(p, m)| *p == provider && Some(&m.id) == self.current(cx).as_ref()).unwrap_or(0);
        ui::focus_input(&self.search, window, cx);
        cx.notify();
    }

    /// Empties the search (as deleting its text does).
    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query.clear();
        self.highlight = 0;
        self.search.update(cx, |field, cx| field.set_text("", window, cx));
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }

    /// Shows a section of the rail (for the checks; a click does the same).
    pub fn show_section(&mut self, provider: Option<ProviderId>, cx: &mut Context<Self>) {
        self.section = provider.map(Section::Provider).unwrap_or(Section::Favorites);
        self.highlight = 0;
        cx.notify();
    }

    /// The model chosen now: the chat's, else its provider's default.
    fn current(&self, cx: &App) -> Option<String> {
        let status = self.hub.read(cx).service.status(self.provider);
        self.model.clone().or_else(|| status.models.iter().find(|m| m.is_default).map(|m| m.id.clone()))
    }

    /// The listed models: a search looks through every provider; otherwise
    /// the rail chooses what is listed.
    pub fn rows(&self, cx: &App) -> Vec<(ProviderId, ModelOption)> {
        let service = &self.hub.read(cx).service;
        let terms: Vec<String> = self.query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        // Hidden models only in a search; each provider's in the order chosen.
        let prefs = &self.prefs;
        ProviderId::ALL
            .into_iter()
            .flat_map(|provider| prefs.arrange(provider, &service.status(provider).models).into_iter().map(move |m| (provider, m)))
            .filter(|(provider, model)| !terms.is_empty() || !prefs.hidden.contains(&favorite_key(*provider, &model.id)))
            .filter(|(provider, model)| match (terms.is_empty(), self.section) {
                (false, _) => true,
                (true, Section::Favorites) => self.favorites.contains(&favorite_key(*provider, &model.id)),
                (true, Section::Provider(p)) => *provider == p,
            })
            .filter(|(provider, model)| {
                let haystack = format!("{} {} {}", model.label, model.id, provider.name()).to_lowercase();
                terms.iter().all(|term| haystack.contains(term))
            })
            .collect()
    }

    fn blocked(&self, provider: ProviderId) -> Option<String> {
        (self.locked && provider != self.provider).then(|| format!("This chat uses {}. Start a new chat to use {}.", self.provider.name(), provider.name()))
    }

    /// Chooses the listed model at `index` (for the checks; a click does the same).
    pub fn pick(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let rows = self.rows(cx);
        let Some((provider, model)) = rows.get(index) else { return false };
        if self.blocked(*provider).is_some() {
            return false;
        }
        self.open = false;
        cx.emit(PickerEvent::Choose(*provider, model.id.clone()));
        cx.notify();
        true
    }

    pub fn toggle_favorite(&mut self, provider: ProviderId, id: &str, cx: &mut Context<Self>) {
        let key = favorite_key(provider, id);
        match self.favorites.iter().position(|f| *f == key) {
            Some(at) => {
                self.favorites.remove(at);
            }
            None => self.favorites.push(key),
        }
        let file = favorites_file();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        if let Err(error) = std::fs::write(&file, serde_json::to_vec(&self.favorites).unwrap_or_default()) {
            log::warn!("chat: could not save favourite models: {error}");
        }
        cx.notify();
    }

    pub fn favorites(&self) -> &[String] {
        &self.favorites
    }

    /// Hide (or show again) a model: hidden ones show only in a search.
    pub fn toggle_hidden(&mut self, provider: ProviderId, id: &str, cx: &mut Context<Self>) {
        let key = favorite_key(provider, id);
        match self.prefs.hidden.iter().position(|h| *h == key) {
            Some(at) => {
                self.prefs.hidden.remove(at);
            }
            None => self.prefs.hidden.push(key),
        }
        self.prefs.write();
        self.highlight = 0;
        cx.notify();
    }

    /// Moves a model up (`by` < 0) or down among its provider's.
    pub fn move_model(&mut self, provider: ProviderId, id: &str, by: isize, cx: &mut Context<Self>) {
        let models = self.hub.read(cx).service.status(provider).models.clone();
        let mut keys: Vec<String> = self.prefs.arrange(provider, &models).iter().map(|m| favorite_key(provider, &m.id)).collect();
        let key = favorite_key(provider, id);
        let Some(at) = keys.iter().position(|k| *k == key) else { return };
        let to = (at as isize + by).clamp(0, keys.len() as isize - 1) as usize;
        let moved = keys.remove(at);
        keys.insert(to, moved);
        self.prefs.order.retain(|k| !k.starts_with(&format!("{}:", provider.key())));
        self.prefs.order.extend(keys);
        self.prefs.write();
        cx.notify();
    }

    /// ⌘1–9 while the picker is open: the listed model at that place (T3's `modelPicker.jump`).
    pub fn jump(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        self.pick(index, cx)
    }

    /// A row's right-click menu: Move up, Move down, Hide (or Show).
    fn row_menu(&self, provider: ProviderId, id: String, cx: &mut Context<Self>) -> impl Fn(::ui::menu::PopupMenu, &mut Window, &mut Context<::ui::menu::PopupMenu>) -> ::ui::menu::PopupMenu + 'static {
        let picker = cx.entity().downgrade();
        let hidden = self.prefs.hidden.contains(&favorite_key(provider, &id));
        move |menu, _, _| {
            let act = |f: fn(&mut ModelPicker, ProviderId, &str, &mut Context<ModelPicker>)| {
                let (picker, id) = (picker.clone(), id.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = picker.update(cx, |this, cx| f(this, provider, &id, cx));
                }
            };
            menu.item(::ui::menu::PopupMenuItem::new("Move up").icon(::ui::menu::icon("arrow-up")).on_click(act(|this, p, id, cx| this.move_model(p, id, -1, cx))))
                .item(::ui::menu::PopupMenuItem::new("Move down").icon(::ui::menu::icon("arrow-down")).on_click(act(|this, p, id, cx| this.move_model(p, id, 1, cx))))
                .separator()
                .item(::ui::menu::PopupMenuItem::new(if hidden { "Show in the list" } else { "Hide from the list" }).icon(::ui::menu::icon(if hidden { "eye" } else { "eye-off" })).on_click(act(|this, p, id, cx| this.toggle_hidden(p, id, cx))))
        }
    }

    fn key(&mut self, key: ui::InputKey, cx: &mut Context<Self>) -> bool {
        let count = self.rows(cx).len();
        match key {
            ui::InputKey::Down | ui::InputKey::Up if count > 0 => {
                let step = if key == ui::InputKey::Down { 1 } else { count - 1 };
                self.highlight = (self.highlight + step) % count;
            }
            ui::InputKey::Enter { .. } => {
                self.pick(self.highlight, cx);
            }
            ui::InputKey::Escape => {
                self.open = false;
                cx.emit(PickerEvent::Dismiss);
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Render for ModelPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().id("chat-model-picker").into_any_element();
        }
        let (text, muted, border, hover, active, accent, warning, surface) = {
            let c = crate::appearance::colors(cx);
            // The floating material (`ui::Colors::floating_*`).
            let u = ::ui::colors(cx);
            (c[Var::NoteText], c[Var::NoteMuted], u.floating_edge(), u.floating_hover(), u.floating_selected(), c[Var::Accent], c[Var::Warning], u.floating())
        };
        let searching = !self.query.trim().is_empty();
        // The rail: favourites, then each provider.
        let rail_button = |id: SharedString, pressed: bool, unavailable: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(34.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(pressed, |d| d.bg(active))
                .when(!pressed, move |d| d.hover(move |s| s.bg(hover)))
                .when(unavailable, |d| d.opacity(0.45))
        };
        let mut rail = div()
            .flex_none()
            .w(px(44.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .py(px(6.))
            .px(px(4.))
            .bg(hover.opacity(0.45))
            .border_r_1()
            .border_color(border)
            .child(
                rail_button("chat-model-rail-favorites".into(), self.section == Section::Favorites && !searching, false)
                    .child(::ui::Icon::filled("star").size_px(px(18.)).color(if self.section == Section::Favorites { text } else { muted }))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.show_section(None, cx);
                        ui::focus_input(&this.search, window, cx);
                    })),
            )
            .child(div().w(px(22.)).h(px(1.)).my(px(2.)).bg(border));
        for provider in ProviderId::ALL {
            let status = self.hub.read(cx).service.status(provider);
            let unavailable = status.state != ProviderState::Ready || self.blocked(provider).is_some();
            rail = rail.child(
                rail_button(format!("chat-model-rail-{}", provider.key()).into(), self.section == Section::Provider(provider) && !searching, unavailable)
                    .child(provider_icon(provider, 18., if self.section == Section::Provider(provider) { text } else { muted }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.show_section(Some(provider), cx);
                        ui::focus_input(&this.search, window, cx);
                    })),
            );
        }
        // The search field and the list.
        let search = div().flex_none().flex().items_center().gap(px(7.)).h(px(38.)).px(px(12.)).border_b_1().border_color(border).child(::ui::Icon::new("search").size(::ui::IconSize::Sm).color(muted)).child(self.search.clone());
        let rows = self.rows(cx);
        let current = self.current(cx);
        let unavailable = match self.section {
            Section::Provider(provider) if !searching => {
                let status = self.hub.read(cx).service.status(provider);
                match status.state {
                    ProviderState::Ready => None,
                    ProviderState::Checking => Some(format!("Checking {}…", provider.name())),
                    _ => Some(status.message.clone().unwrap_or_else(|| format!("{} is unavailable.", provider.name()))),
                }
            }
            _ => None,
        };
        let empty = |message: String| ::ui::StyledExt::text_style(div().px(px(14.)).py(px(18.)), ::ui::Type::Small).text_color(muted).child(message);
        let list = if let Some(message) = unavailable {
            empty(message).into_any_element()
        } else if rows.is_empty() {
            empty(if self.section == Section::Favorites && !searching { "Star a model to keep it here.".into() } else { "No models found".into() }).into_any_element()
        } else {
            let mut list = div().id("chat-model-list").flex_1().min_h_0().overflow_y_scroll().p(px(4.)).flex().flex_col();
            for (index, (provider, model)) in rows.into_iter().enumerate() {
                let key = favorite_key(provider, &model.id);
                let starred = self.favorites.contains(&key);
                let selected = provider == self.provider && current.as_deref() == Some(model.id.as_str());
                let blocked = self.blocked(provider).is_some();
                let highlighted = index == self.highlight;
                let id = model.id.clone();
                let row = div()
                    .id(SharedString::from(format!("chat-model-{index}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .flex_none()
                    .pl(px(8.))
                    .pr(px(4.))
                    .rounded(::ui::radius::MD)
                    .when(!blocked, |d| d.cursor_pointer())
                    .when(blocked, |d| d.opacity(0.5))
                    .when(highlighted, |d| d.bg(hover))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.highlight != index {
                            this.highlight = index;
                            cx.notify_visual();
                        }
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.pick(index, cx);
                    }))
                    .context_menu(self.row_menu(provider, model.id.clone(), cx))
                    // One line (T3's `ModelListRow`, 67eebaca2): the mark, the
                    // name at 14 px, "Default" muted after it.
                    .child(provider_icon(provider, 16., text))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_baseline()
                            .gap(px(6.))
                            .child(div().min_w_0().text_size(px(14.)).line_height(px(20.)).text_color(text).whitespace_nowrap().overflow_hidden().text_ellipsis().child(model.label.clone()))
                            .when(model.is_default, |d| d.child(div().flex_none().text_size(px(12.)).text_color(muted).child("Default"))),
                    )
                    // A hidden model, found by a search: marked as hidden.
                    .when(self.prefs.hidden.contains(&key), |d| d.child(::ui::Icon::new("eye-off").size(::ui::IconSize::Xs).color(muted)))
                    .when(selected, |d| d.child(::ui::Icon::new("check").size(::ui::IconSize::Sm).color(accent)))
                    .child(
                        div()
                            .id(SharedString::from(format!("chat-model-star-{index}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(24.))
                            .flex_none()
                            .cursor_pointer()
                            .when(!starred && !highlighted, |d| d.opacity(0.))
                            .child(if starred { ::ui::Icon::filled("star").size_px(px(13.)).color(warning) } else { ::ui::Icon::new("star").size_px(px(13.)).color(muted) })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.toggle_favorite(provider, &id, cx);
                            })),
                    );
                list = list.child(row);
            }
            list.into_any_element()
        };
        // The floating material (November 4, 2026; it was a hand-built
        // surface with a soft shadow): `ui::Panel`'s fill, edge, radius and
        // dark depth shadow, faded and blurred where it floats.
        let _ = (border, surface);
        ::ui::Panel::popover()
            .p_0()
            .w(px(360.))
            .h(px(346.))
            .flex_row()
            .text_size(px(13.))
            .child(div().id("chat-model-picker").key_context("ChatModelPicker").size_full().flex().flex_row()
            .on_action(cx.listener(|this, _: &PickModel1, _, cx| { this.jump(0, cx); }))
            .on_action(cx.listener(|this, _: &PickModel2, _, cx| { this.jump(1, cx); }))
            .on_action(cx.listener(|this, _: &PickModel3, _, cx| { this.jump(2, cx); }))
            .on_action(cx.listener(|this, _: &PickModel4, _, cx| { this.jump(3, cx); }))
            .on_action(cx.listener(|this, _: &PickModel5, _, cx| { this.jump(4, cx); }))
            .on_action(cx.listener(|this, _: &PickModel6, _, cx| { this.jump(5, cx); }))
            .on_action(cx.listener(|this, _: &PickModel7, _, cx| { this.jump(6, cx); }))
            .on_action(cx.listener(|this, _: &PickModel8, _, cx| { this.jump(7, cx); }))
            .on_action(cx.listener(|this, _: &PickModel9, _, cx| { this.jump(8, cx); }))
            .child(rail)
            .child(div().flex_1().min_w_0().flex().flex_col().child(search).child(list)))
            .into_any_element()
    }
}
