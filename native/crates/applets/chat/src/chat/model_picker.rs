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
use ::ui::menu::ContextMenuExt as _;
use chat_model::models::{Trait, TraitKind};
use chat_model::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::palette::Var;
use std::path::Path;

/// A provider's colour: Claude's orange (#d97757), Codex in `color` (the
/// text's, as T3 draws it).
pub fn provider_color(provider: ProviderId, color: Hsla) -> Hsla {
    match provider {
        ProviderId::Claude => rgb(0xd97757).into(),
        ProviderId::Codex | ProviderId::OpenCode | ProviderId::Antigravity => color,
    }
}

/// A provider's mark at `size` px, in [`provider_color`].
pub fn provider_icon(provider: ProviderId, size: f32, color: Hsla) -> Svg {
    let color = provider_color(provider, color);
    svg().path(SharedString::from(format!("provider-icons/{}.svg", provider.key()))).size(px(size)).flex_none().text_color(color)
}

/// What the model trigger shows after the model's name (T3 Code's
/// `describeComposerEffort`, upstream 67eebaca2): the effort's name or bars
/// (Settings → Chat, "Effort shows as"; Max is always named), a bolt for
/// fast mode, and the context window. `detail` names it for the tooltip.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriggerTraits {
    pub word: Option<String>,
    pub bars: Option<(usize, usize)>,
    pub fast: bool,
    pub context_window: Option<String>,
    pub detail: Option<String>,
}

pub fn trigger_traits(traits: &[Trait], display: note_model::settings::EffortDisplay) -> TriggerTraits {
    let (reasoning, _, fast) = column_parts(traits);
    let glyph = reasoning.filter(|t| t.kind == TraitKind::Effort).and_then(chat_model::models::effort_glyph);
    let word = match (&glyph, reasoning) {
        (Some(g), _) => g.special.clone().or_else(|| (display == note_model::settings::EffortDisplay::Label).then(|| g.label.clone())),
        (None, Some(t)) if t.kind == TraitKind::Thinking => Some(format!("{} {}", t.label, t.value_label())),
        (None, Some(t)) => Some(t.value_label()),
        (None, None) => None,
    };
    let bars = glyph.as_ref().filter(|_| word.is_none()).map(|g| (g.filled, g.count));
    let fast = fast.is_some_and(|t| t.value == "on");
    let context_window = traits.iter().find(|t| t.kind == TraitKind::ContextWindow).map(Trait::value_label);
    let detail = {
        let parts: Vec<String> = traits
            .iter()
            .map(|t| match t.kind {
                TraitKind::Effort => t.value_label(),
                TraitKind::Fast => {
                    if t.value == "on" {
                        "Fast".into()
                    } else {
                        String::new()
                    }
                }
                _ => format!("{} {}", t.label, t.value_label()),
            })
            .filter(|p| !p.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    };
    TriggerTraits { word, bars, fast, context_window, detail }
}

/// The composer's model trigger: the provider's mark, the model, then its
/// effort, a bolt for fast mode and the context window, in one
/// `ui::ComposerControl` (T3 Code's at 67eebaca2, which has no chevron).
/// `compact` (very narrow panes) leaves the mark alone, the rest in its tooltip.
pub fn trigger(
    provider: ProviderId,
    label: String,
    traits: &TriggerTraits,
    size: ::ui::Size,
    compact: bool,
    open: bool,
    cx: &App,
) -> ::ui::ComposerControl {
    let c = ::ui::colors(cx);
    let small = size != ::ui::Size::Md;
    let mark = if small { 14. } else { 16. };
    let control = ::ui::ComposerControl::new("chat-model").with_size(size).open(open).leading(provider_icon(provider, mark, c.foreground));
    if compact {
        return control;
    }
    let ink = if open { c.foreground } else { c.muted_foreground };
    let has_suffix = traits.word.is_some() || traits.bars.is_some() || traits.fast || traits.context_window.is_some();
    let suffix = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .text_color(ink)
        .group_hover(::ui::button::GROUP, |s| s.text_color(c.hover_foreground))
        .when_some(traits.word.clone(), |d, word| d.child(div().max_w(px(96.)).truncate().child(word)))
        .when_some(traits.bars, |d, (filled, count)| {
            let bars = ::ui::EffortBars::new(filled, count).color(ink);
            d.child(if small { bars.small() } else { bars })
        })
        .when(traits.fast, |d| d.child(::ui::Icon::filled("zap").size_px(px(12.)).color(ink)))
        .when_some(traits.context_window.clone(), |d, window| d.child(div().max_w(px(96.)).truncate().text_size(px(12.)).child(window)));
    control.label(label).label_max(px(160.)).when(has_suffix, |d| d.child(suffix))
}

/// The traits split as the docked column shows them (T3's `columnControls`
/// and `splitSpeed`): the reasoning control (the effort, else thinking), the
/// other options, and fast mode, which the footer's Speed control takes.
pub fn column_parts(traits: &[Trait]) -> (Option<&Trait>, Vec<&Trait>, Option<&Trait>) {
    let fast = traits.iter().find(|t| t.kind == TraitKind::Fast);
    let reasoning = traits.iter().find(|t| t.kind == TraitKind::Effort).or_else(|| traits.iter().find(|t| t.kind == TraitKind::Thinking));
    let others = traits.iter().filter(|t| t.kind != TraitKind::Fast && Some(*t) != reasoning).collect();
    (reasoning, others, fast)
}

/// The traits menu's choices (a heading per trait, then its choices, the
/// chosen one checked) as `ui` menu rows, for a popover outside the
/// composer (Settings → Text generation's effort). `pick` gets the change;
/// each choice's bounds go to `drawn` by its id, for verification runs.
pub fn trait_rows(
    prefix: &'static str,
    traits: &[Trait],
    drawn: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
    cx: &App,
    pick: impl Fn(SettingsPatch, &mut Window, &mut App) + Clone + 'static,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for (at, t) in traits.iter().enumerate() {
        rows.push(::ui::menu_label(t.label, cx).into_any_element());
        for (index, choice) in t.options.iter().enumerate() {
            let (patch, pick) = (t.patch(&choice.id), pick.clone());
            let row = ::ui::MenuRow::new((prefix, at * 100 + index), choice.label.clone())
                .checked(t.value == choice.id)
                .on_click(move |_, window, cx| pick(patch.clone(), window, cx));
            let row = match &choice.description {
                Some(description) => row.description(description.clone()).into_any_element(),
                None => row.into_any_element(),
            };
            let (drawn, id) = (drawn.clone(), choice.id.clone());
            rows.push(
                div()
                    .relative()
                    .child(row)
                    .child(
                        canvas(
                            move |b, _, _| {
                                drawn.borrow_mut().insert(id.clone(), b);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .into_any_element(),
            );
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
        (ProviderState::Checking, ProviderId::OpenCode) => ("Checking OpenCode…".to_owned(), "Starting OpenCode on this computer to list its models.".to_owned()),
        (ProviderState::Checking, ProviderId::Antigravity) => ("Checking Antigravity…".to_owned(), "Starting Antigravity’s CLI on this computer to list its models.".to_owned()),
        (ProviderState::Missing, ProviderId::Codex) => ("Codex isn’t installed".to_owned(), "Chat uses the Codex CLI on this computer. Install it (for example `npm install -g @openai/codex`), then check again.".to_owned()),
        (ProviderState::Missing, ProviderId::Claude) => ("Claude Code isn’t installed".to_owned(), "Chat uses Claude Code on this computer. Install it (for example `npm install -g @anthropic-ai/claude-code`), then check again.".to_owned()),
        (ProviderState::Missing, ProviderId::Antigravity) => ("Antigravity isn’t installed".to_owned(), "Chat uses Google Antigravity’s CLI (`agy`) on this computer, with your Google sign-in. Install it (for example `brew install --cask antigravity`), sign in by running `agy`, then check again.".to_owned()),
        (ProviderState::Missing, ProviderId::OpenCode) => ("OpenCode isn’t installed".to_owned(), "Chat uses OpenCode 2 on this computer, with the providers it’s signed in to (OpenRouter, for example). Install it (`npm install -g @opencode/cli`), sign in with `opencode auth login`, then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Codex) => ("Sign in to Codex".to_owned(), "Run `codex login` in a terminal, then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Claude) => ("Sign in to Claude Code".to_owned(), "Run `claude` in a terminal and sign in, then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Antigravity) => ("Sign in to Antigravity".to_owned(), "Run `agy` in a terminal and sign in with Google, then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::OpenCode) => ("Sign OpenCode in to a model provider".to_owned(), "Run `opencode auth login` in a terminal and choose OpenRouter (or another provider), then check again.".to_owned()),
        (ProviderState::Error, _) => (format!("{name} is unavailable"), status.message.clone().unwrap_or_else(|| format!("{name} did not respond."))),
    };
    // T3's provider banner (`ComposerBanner` with Refresh, `e27e12d9b`): on
    // the composer, the provider's mark, a medium title over the reason.
    let checking = status.state == ProviderState::Checking;
    let mut banner = ::ui::Banner::new(id)
        .tone(if checking { ::ui::Tone::Neutral } else { ::ui::Tone::Warning })
        .spacious()
        .icon(provider_icon(provider, 14., c.foreground))
        .content(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w_0()
                .child(div().font_weight(::ui::tokens::CONTROL_WEIGHT).text_color(c.foreground).child(title))
                .child(div().text_color(c.muted_foreground).child(body)),
        );
    if !checking {
        let hub = hub.clone();
        banner = banner.action(
            ::ui::Button::new(SharedString::from(format!("chat-provider-check-{}", provider.key())))
                .icon("refresh-cw")
                .label("Check again")
                .ghost()
                .xsmall()
                .on_click(move |_, _, cx| check_again(&hub, provider, cx)),
        );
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
            ProviderId::OpenCode => hub.service.opencode = checking,
            ProviderId::Antigravity => hub.service.antigravity = checking,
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
    /// Docked, the picker stays open on the new model's levels.
    Choose(ProviderId, String),
    /// The docked column or footer changed a trait or the permissions.
    Configure(SettingsPatch),
    /// The docked column's "Share what's open" switch.
    ShareWorkspace(bool),
    /// Closed without a choice (Escape, or a press outside it).
    Dismiss,
}

/// What the docked effort column and footer show (T3 Code's
/// `ComposerEffortColumn` and `ComposerPickerFooter`, upstream 67eebaca2):
/// the chat's model, its traits, its permissions, and whether it shares
/// what's open. The composer's picker reads it from its pane as it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Dock {
    pub model_label: String,
    pub traits: Vec<Trait>,
    pub modes: Vec<RuntimeMode>,
    pub mode: RuntimeMode,
    pub share: bool,
    /// What a message would tell the agent now (the sharing switch's tooltip).
    pub share_preview: Option<String>,
    /// The provider's name, for the sharing switch's tooltip.
    pub agent: &'static str,
    /// Too narrow for the columns side by side: the effort column goes
    /// under the list (T3's `max-sm` layout).
    pub stacked: bool,
    /// The widest the popup may be (the pane, less its margins).
    pub max_width: f32,
}

/// A row of the docked column, in keyboard order.
#[derive(Clone, Debug, PartialEq)]
enum ColumnRow {
    /// A reasoning level (or Thinking's On and Off): the trait's index, the option's.
    Level(usize, usize),
    /// A two-state option, toggled in place.
    Switch(usize),
    /// A select besides reasoning: its choices open beside the column.
    Menu(usize),
    /// "Share what's open".
    Share,
}

fn column_rows(dock: &Dock) -> Vec<ColumnRow> {
    let (reasoning, others, _) = column_parts(&dock.traits);
    let index = |t: &Trait| dock.traits.iter().position(|x| x == t).unwrap_or(0);
    let mut rows = Vec::new();
    if let Some(t) = reasoning {
        rows.extend((0..t.options.len()).map(|o| ColumnRow::Level(index(t), o)));
    }
    for t in others {
        let on_off = t.options.len() == 2 && t.options.iter().any(|o| o.id == "on") && t.options.iter().any(|o| o.id == "off");
        rows.push(if on_off { ColumnRow::Switch(index(t)) } else { ColumnRow::Menu(index(t)) });
    }
    rows.push(ColumnRow::Share);
    rows
}

/// Where keys go while the picker is open (the search field keeps focus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    List,
    Effort,
}

/// A small menu open inside the docked picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Submenu {
    /// A select's choices, beside its row: the trait's index.
    Option(usize),
    Permissions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Favorites,
    Provider(ProviderId),
}

fn favorite_key(provider: ProviderId, id: &str) -> String {
    format!("{}:{id}", provider.key())
}

gpui_kit::actions!(
    chat_model_picker,
    [PickModel1, PickModel2, PickModel3, PickModel4, PickModel5, PickModel6, PickModel7, PickModel8, PickModel9]
);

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
/// A model and its traits, as a chat starts on it (T3 Code's
/// `ModelSelection` with its `options`): the model for new chats, the
/// tutor's, and the one last used. `None` traits are the model's defaults.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelChoice {
    pub provider: ProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
}

/// Claude's default model and traits (a new chat before any was used).
impl Default for ModelChoice {
    fn default() -> ModelChoice {
        ModelChoice { provider: ProviderId::Claude, model: None, effort: None, fast: None, thinking: None, context_window: None }
    }
}

impl ModelChoice {
    /// `model` on `provider` as just chosen: its traits start over.
    pub fn chosen(provider: ProviderId, model: &str) -> ModelChoice {
        ModelChoice { provider, model: Some(model.to_owned()), ..ModelChoice::default() }
    }

    pub fn of(settings: &ChatSettings) -> ModelChoice {
        ModelChoice {
            provider: settings.provider(),
            model: settings.model.clone(),
            effort: settings.effort.clone(),
            fast: settings.fast,
            thinking: settings.thinking,
            context_window: settings.context_window,
        }
    }

    /// As a chat's settings in `mode`.
    pub fn settings(&self, mode: RuntimeMode) -> ChatSettings {
        ChatSettings {
            mode,
            provider: Some(self.provider),
            model: self.model.clone(),
            effort: self.effort.clone(),
            fast: self.fast,
            thinking: self.thinking,
            context_window: self.context_window,
            ..Default::default()
        }
    }

    /// A new chat's settings in `mode`, every trait set (`None` included).
    pub fn patch(&self, mode: RuntimeMode) -> SettingsPatch {
        SettingsPatch {
            provider: Some(self.provider),
            mode: Some(mode),
            model: Some(self.model.clone()),
            effort: Some(self.effort.clone()),
            fast: Some(self.fast),
            context_window: Some(self.context_window),
            thinking: Some(self.thinking),
        }
    }

    /// Applies a trait menu's change.
    pub fn with(mut self, patch: &SettingsPatch) -> ModelChoice {
        if let Some(effort) = &patch.effort {
            self.effort = effort.clone();
        }
        if let Some(fast) = patch.fast {
            self.fast = fast;
        }
        if let Some(thinking) = patch.thinking {
            self.thinking = thinking;
        }
        if let Some(window) = patch.context_window {
            self.context_window = window;
        }
        self
    }
}

fn read_choice(name: &str) -> Option<ModelChoice> {
    let bytes = std::fs::read(super::store_root().join(name)).ok()?;
    serde_json::from_slice::<ModelChoice>(&bytes).ok()
}

fn write_choice(name: &str, choice: Option<&ModelChoice>) {
    let file = super::store_root().join(name);
    let written = match choice {
        Some(choice) => {
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
            std::fs::write(&file, serde_json::to_vec(choice).unwrap_or_default())
        }
        None => std::fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
    };
    if let Err(error) = written {
        log::warn!("chat: could not save {name}: {error}");
    }
}

const LAST_MODEL: &str = "chat-last-model.json";
const NEW_CHAT_MODEL: &str = "chat-new-chat-model.json";
const TUTOR_MODEL: &str = "learn-tutor-model.json";

/// Remembers the model and traits last chosen or sent with, for Automatic.
pub fn remember_model(settings: &ChatSettings) {
    let last = ModelChoice::of(settings);
    if read_choice(LAST_MODEL).as_ref() != Some(&last) {
        write_choice(LAST_MODEL, Some(&last));
    }
}

/// Settings → Chat, "Model for new chats" (T3 Code's New threads → Model,
/// `defaultModelSelection`, with its effort and other options): a fixed
/// model and traits, or `None` for Automatic.
pub fn new_chat_setting() -> Option<ModelChoice> {
    read_choice(NEW_CHAT_MODEL).filter(|c| c.model.is_some())
}

pub fn set_new_chat_setting(choice: Option<ModelChoice>) {
    write_choice(NEW_CHAT_MODEL, choice.as_ref());
}

/// The model and traits a new chat starts on: the setting's, else
/// (Automatic) the last used, else Claude's default.
pub fn new_chat_model() -> ModelChoice {
    new_chat_setting().or_else(|| read_choice(LAST_MODEL)).unwrap_or_default()
}

/// Settings → Chat, "Tutor model" (Macklin, November 11, 2026: changing the
/// default model "doesn't seem to change default tutor model"): the model
/// and traits every lesson's tutor chats start on, `None` for the same as
/// new chats. Lessons don't record a model of their own.
pub fn tutor_setting() -> Option<ModelChoice> {
    read_choice(TUTOR_MODEL).filter(|c| c.model.is_some())
}

pub fn set_tutor_setting(choice: Option<ModelChoice>) {
    write_choice(TUTOR_MODEL, choice.as_ref());
}

/// The model and traits a lesson's tutor chats start on.
pub fn tutor_model() -> ModelChoice {
    tutor_setting().unwrap_or_else(new_chat_model)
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
        Some(choice) => std::fs::create_dir_all(file.parent().unwrap_or(&file))
            .and_then(|_| std::fs::write(&file, serde_json::to_vec(choice).unwrap_or_default())),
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
        TextFeature::Text => {
            text_model_setting(TextFeature::Text).unwrap_or_else(|| text_generation::TextModel::default_for(new_chat_model().provider))
        }
    }
}

/// [`text_model`] as `app_core::text_models` hands it out (note suggestions):
/// asked through `chat_runtime::titles::ask_json`.
pub fn text_asker(feature: TextFeature, cx: &App) -> crate::text_models::Asker {
    let model = text_model(feature, cx);
    crate::text_models::Asker::new(model.provider.name(), model.model.clone(), move |prompt, schema, timeout_ms| {
        chat_runtime::titles::ask_json(&model, prompt, schema, timeout_ms)
    })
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
        for provider in [ProviderId::Claude, ProviderId::Codex, ProviderId::OpenCode, ProviderId::Antigravity] {
            choices.extend(
                service
                    .status(provider)
                    .models
                    .iter()
                    .map(|m| (Some((provider, m.id.clone())), format!("{} · {}", m.label, provider.name()))),
            );
        }
    }
    if let Some(ModelChoice { provider, model: Some(model), .. }) = new_chat_setting()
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
    /// The composer's chat, for the docked column and footer; `None` (the
    /// Settings dialog's picker) closes on a pick, as before.
    dock: Option<std::rc::Rc<dyn Fn(&App) -> Option<Dock>>>,
    column: Column,
    /// The column's keyboard row; `None` follows the chosen level.
    effort_row: Option<usize>,
    submenu: Option<(Submenu, usize)>,
    /// Rows' bounds, to place a submenu beside its row.
    placed: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
    /// Told when the docked popup's drawn height changes, so its host can
    /// place it (it slides down over the composer when room above is short).
    on_resize: Option<std::rc::Rc<dyn Fn(&mut App)>>,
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
                    // Typing goes back to the list.
                    this.column = Column::List;
                    this.submenu = None;
                    cx.notify();
                });
            });
            let keys = weak.clone();
            field.on_key(move |key, _, cx| keys.update(cx, |this, cx| this.key(key, cx)).unwrap_or(false));
            field.set_color(::ui::colors(cx).document_foreground);
            field
        });
        ModelPicker {
            hub,
            search,
            open: false,
            query: String::new(),
            section: Section::Provider(ProviderId::Codex),
            highlight: 0,
            favorites: read_favorites(),
            prefs: ModelPrefs::read(),
            provider: ProviderId::Codex,
            model: None,
            locked: false,
            dock: None,
            column: Column::List,
            effort_row: None,
            submenu: None,
            placed: Default::default(),
            on_resize: None,
            _keys: {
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
            },
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Docks the effort column and footer beside the list, read from the
    /// composer's chat as the picker draws.
    pub fn set_dock(&mut self, dock: impl Fn(&App) -> Option<Dock> + 'static) {
        self.dock = Some(std::rc::Rc::new(dock));
    }

    pub fn on_resize(&mut self, f: impl Fn(&mut App) + 'static) {
        self.on_resize = Some(std::rc::Rc::new(f));
    }

    /// The docked popup's height as last drawn (0 before it has been).
    pub fn height(&self) -> f32 {
        if !self.open {
            return 0.;
        }
        self.placed.borrow().get("root").map(|b| f32::from(b.size.height)).unwrap_or(0.)
    }

    fn dock(&self, cx: &App) -> Option<Dock> {
        self.dock.as_ref().and_then(|f| f(cx))
    }

    /// Whether keys go to the effort column (for the checks).
    pub fn effort_focused(&self) -> bool {
        self.open && self.column == Column::Effort
    }

    /// The effort column's keyboard row while keys are on it (for the checks).
    pub fn effort_row_for_test(&self, cx: &App) -> Option<usize> {
        self.effort_focused().then(|| self.dock(cx).map(|dock| self.effort_row(&dock))).flatten()
    }

    /// Moves keys to the effort column, on the chosen level (⇧⌘E, → in an
    /// empty search, and after a model is picked).
    pub fn focus_effort(&mut self, cx: &mut Context<Self>) {
        if self.dock.is_some() {
            self.column = Column::Effort;
            self.effort_row = None;
            self.submenu = None;
            cx.notify();
        }
    }

    /// The column's keyboard row: the one moved to, else the chosen level,
    /// else the first.
    fn effort_row(&self, dock: &Dock) -> usize {
        let rows = column_rows(dock);
        self.effort_row.filter(|r| *r < rows.len()).unwrap_or_else(|| {
            rows.iter()
                .position(|row| matches!(row, ColumnRow::Level(t, o) if dock.traits[*t].options[*o].id == dock.traits[*t].value))
                .unwrap_or(0)
        })
    }

    /// Chooses a column row: a level, a switch's other state, a select's
    /// choices, or sharing.
    fn activate(&mut self, row: &ColumnRow, dock: &Dock, cx: &mut Context<Self>) {
        match *row {
            ColumnRow::Level(t, o) => {
                let t = &dock.traits[t];
                cx.emit(PickerEvent::Configure(t.patch(&t.options[o].id)));
            }
            ColumnRow::Switch(t) => {
                let t = &dock.traits[t];
                cx.emit(PickerEvent::Configure(t.patch(if t.value == "on" { "off" } else { "on" })));
            }
            ColumnRow::Menu(t) => {
                let at = dock.traits[t].options.iter().position(|o| o.id == dock.traits[t].value).unwrap_or(0);
                self.submenu = Some((Submenu::Option(t), at));
            }
            ColumnRow::Share => cx.emit(PickerEvent::ShareWorkspace(!dock.share)),
        }
        cx.notify();
    }

    /// Opens the footer's permissions menu (from the composer's key for it).
    pub fn open_permissions(&mut self, cx: &mut Context<Self>) {
        if let Some(dock) = self.dock(cx) {
            self.submenu = Some((Submenu::Permissions, dock.modes.iter().position(|m| *m == dock.mode).unwrap_or(0)));
            cx.notify();
        }
    }

    /// A submenu's choices: (label, description, checked, patch).
    fn submenu_rows(&self, menu: Submenu, dock: &Dock) -> Vec<(String, Option<String>, bool, SettingsPatch)> {
        match menu {
            Submenu::Option(t) => {
                let t = &dock.traits[t];
                t.options.iter().map(|o| (o.label.clone(), o.description.clone(), o.id == t.value, t.patch(&o.id))).collect()
            }
            Submenu::Permissions => dock
                .modes
                .iter()
                .map(|m| {
                    (
                        m.label().to_owned(),
                        Some(m.description().to_owned()),
                        *m == dock.mode,
                        SettingsPatch { mode: Some(*m), ..Default::default() },
                    )
                })
                .collect(),
        }
    }

    /// → from the search: into the effort column when the search is empty.
    fn right(&mut self, cx: &mut Context<Self>) -> bool {
        if self.column == Column::List && self.query.is_empty() && self.dock.is_some() {
            self.focus_effort(cx);
            return true;
        }
        if self.column == Column::Effort
            && let Some(dock) = self.dock(cx)
            && let Some(row @ ColumnRow::Menu(_)) = column_rows(&dock).get(self.effort_row(&dock)).cloned()
        {
            self.activate(&row, &dock, cx);
            return true;
        }
        false
    }

    /// ← from the column (or a submenu): back a step.
    fn left(&mut self, cx: &mut Context<Self>) -> bool {
        if matches!(self.submenu, Some((Submenu::Option(_), _))) {
            self.submenu = None;
        } else if self.column == Column::Effort && self.submenu.is_none() {
            self.column = Column::List;
        } else {
            return false;
        }
        cx.notify();
        true
    }

    /// Opens on the chat's provider with its model highlighted.
    pub fn open(&mut self, provider: ProviderId, model: Option<String>, locked: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.provider = provider;
        self.model = model;
        self.locked = locked;
        self.column = Column::List;
        self.effort_row = None;
        self.submenu = None;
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
        (self.locked && provider != self.provider)
            .then(|| format!("This chat uses {}. Start a new chat to use {}.", self.provider.name(), provider.name()))
    }

    /// Chooses the listed model at `index` (for the checks; a click does the same).
    pub fn pick(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let rows = self.rows(cx);
        let Some((provider, model)) = rows.get(index) else { return false };
        if self.blocked(*provider).is_some() {
            return false;
        }
        // Docked, it stays open and keys move to the new model's levels (T3).
        if self.dock.is_some() {
            self.model = Some(model.id.clone());
            self.provider = *provider;
            self.column = Column::Effort;
            self.effort_row = None;
            self.submenu = None;
        } else {
            self.open = false;
        }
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
    fn row_menu(
        &self,
        provider: ProviderId,
        id: String,
        cx: &mut Context<Self>,
    ) -> impl Fn(::ui::menu::PopupMenu, &mut Window, &mut Context<::ui::menu::PopupMenu>) -> ::ui::menu::PopupMenu + 'static {
        let picker = cx.entity().downgrade();
        let hidden = self.prefs.hidden.contains(&favorite_key(provider, &id));
        move |menu, _, _| {
            let act = |f: fn(&mut ModelPicker, ProviderId, &str, &mut Context<ModelPicker>)| {
                let (picker, id) = (picker.clone(), id.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = picker.update(cx, |this, cx| f(this, provider, &id, cx));
                }
            };
            menu.item(
                ::ui::menu::PopupMenuItem::new("Move up")
                    .icon(::ui::menu::icon("arrow-up"))
                    .on_click(act(|this, p, id, cx| this.move_model(p, id, -1, cx))),
            )
            .item(
                ::ui::menu::PopupMenuItem::new("Move down")
                    .icon(::ui::menu::icon("arrow-down"))
                    .on_click(act(|this, p, id, cx| this.move_model(p, id, 1, cx))),
            )
            .separator()
            .item(
                ::ui::menu::PopupMenuItem::new(if hidden { "Show in the list" } else { "Hide from the list" })
                    .icon(::ui::menu::icon(if hidden { "eye" } else { "eye-off" }))
                    .on_click(act(|this, p, id, cx| this.toggle_hidden(p, id, cx))),
            )
        }
    }

    fn key(&mut self, key: ui::InputKey, cx: &mut Context<Self>) -> bool {
        // → from an empty search moves into the effort column, ← back (T3).
        match key {
            ui::InputKey::Right => return self.right(cx),
            ui::InputKey::Left => return self.left(cx),
            _ => {}
        }
        if (self.submenu.is_some() || self.column == Column::Effort)
            && let Some(dock) = self.dock(cx)
        {
            return self.column_key(key, &dock, cx);
        }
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

    /// ↑↓ ↵ Esc in the effort column or a submenu. Up and Down stop at the
    /// ends, as T3's column does.
    fn column_key(&mut self, key: ui::InputKey, dock: &Dock, cx: &mut Context<Self>) -> bool {
        if let Some((menu, at)) = self.submenu {
            let rows = self.submenu_rows(menu, dock);
            match key {
                ui::InputKey::Up => self.submenu = Some((menu, at.saturating_sub(1))),
                ui::InputKey::Down => self.submenu = Some((menu, (at + 1).min(rows.len().saturating_sub(1)))),
                ui::InputKey::Enter { .. } => {
                    if let Some((_, _, _, patch)) = rows.into_iter().nth(at) {
                        cx.emit(PickerEvent::Configure(patch));
                    }
                    self.submenu = None;
                }
                ui::InputKey::Escape => self.submenu = None,
                _ => return false,
            }
            cx.notify();
            return true;
        }
        let rows = column_rows(dock);
        let at = self.effort_row(dock);
        match key {
            ui::InputKey::Up => self.effort_row = Some(at.saturating_sub(1)),
            ui::InputKey::Down => self.effort_row = Some((at + 1).min(rows.len().saturating_sub(1))),
            ui::InputKey::Enter { .. } => {
                if let Some(row) = rows.get(at).cloned() {
                    self.effort_row = Some(at);
                    self.activate(&row, dock, cx);
                }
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

    /// The docked effort column (T3's `ComposerEffortColumn`): a header
    /// naming the control and the model, then the levels, each other option
    /// on a row of its own, and "Share what's open".
    fn render_column(&self, dock: &Dock, cx: &mut Context<Self>) -> Stateful<Div> {
        let u = *::ui::colors(cx);
        let (text, muted, edge, hover) = (u.foreground, u.muted_foreground, u.floating_edge(), u.floating_hover());
        let (reasoning, others, _) = column_parts(&dock.traits);
        let heading = reasoning.map(|t| t.label).unwrap_or(if others.is_empty() { "Effort" } else { "Options" });
        let rows = column_rows(dock);
        let keyed = (self.column == Column::Effort && self.submenu.is_none()).then(|| self.effort_row(dock));
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(38.))
            .px(px(12.))
            .border_b_1()
            .border_color(edge)
            .child(div().flex_none().text_size(px(14.)).text_color(muted).child(heading))
            .child(div().ml_auto().min_w_0().truncate().text_size(px(12.)).text_color(muted).child(dock.model_label.clone()));
        let row_base = |id: SharedString, keyed: bool| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .w_full()
                .px(px(8.))
                .rounded(::ui::radius::SM)
                .cursor_pointer()
                .text_size(px(14.))
                .text_color(text)
                .hover(move |s| s.bg(hover))
                .when(keyed, move |d| d.bg(hover))
        };
        // An option's name over its value (T3's `OptionRowText`).
        let two_line = |label: &str, value: String| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().text_size(px(12.)).text_color(muted).child(label.to_owned()))
                .child(div().truncate().child(value))
        };
        let picker = cx.entity().downgrade();
        let mut body = div()
            .id("chat-effort-rows")
            .when(!dock.stacked, |d| d.flex_1())
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(8.))
            .pt(px(8.))
            .pb(px(6.));
        if reasoning.is_none() && others.is_empty() {
            body = body
                .child(div().flex().items_center().h(px(32.)).px(px(8.)).text_size(px(14.)).text_color(muted).child("No effort levels"));
        }
        let mut separated = false;
        for (index, row) in rows.iter().enumerate() {
            let is_keyed = keyed == Some(index);
            let click = {
                let (picker, row, dock) = (picker.clone(), row.clone(), dock.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = picker.update(cx, |this, cx| {
                        this.column = Column::Effort;
                        this.effort_row = Some(index);
                        this.activate(&row, &dock, cx);
                    });
                }
            };
            // A rule between the levels and the other options.
            if !separated && !matches!(row, ColumnRow::Level(..)) {
                separated = true;
                if reasoning.is_some() {
                    body = body.child(div().flex_none().h(px(1.)).mx(px(-8.)).my(px(4.)).bg(edge));
                }
            }
            let element = match row {
                ColumnRow::Level(t, o) => {
                    let t = &dock.traits[*t];
                    let option = &t.options[*o];
                    let selected = option.id == t.value;
                    let is_default = t.default.as_deref() == Some(option.id.as_str());
                    row_base(SharedString::from(format!("chat-effort-{}", option.id)), is_keyed)
                        .h(px(32.))
                        .child(div().flex_1().min_w_0().truncate().child(option.label.clone()))
                        .when(selected, |d| d.child(::ui::Icon::new("check").size_px(px(14.)).color(text)))
                        .when(!selected && is_default, |d| {
                            d.child(div().flex_none().text_size(px(12.)).text_color(muted.opacity(0.7)).child("Default"))
                        })
                        .on_click(click)
                        .into_any_element()
                }
                ColumnRow::Switch(t) => {
                    let t = &dock.traits[*t];
                    let on = t.value == "on";
                    row_base(SharedString::from(format!("chat-effort-switch-{}", t.label)), is_keyed)
                        .py(px(4.))
                        .child(two_line(t.label, if on { "On".into() } else { "Off".into() }))
                        .child(
                            ::ui::Switch::new(SharedString::from(format!("chat-effort-switch-{}-toggle", t.label)))
                                .with_size(::ui::Size::Sm)
                                .checked(on)
                                .on_change({
                                    let click = click.clone();
                                    move |_, window, cx| click(&ClickEvent::default(), window, cx)
                                }),
                        )
                        .on_click(click)
                        .into_any_element()
                }
                ColumnRow::Menu(t_at) => {
                    let t = &dock.traits[*t_at];
                    let open = matches!(self.submenu, Some((Submenu::Option(at), _)) if at == *t_at);
                    let placed = self.placed.clone();
                    let key = format!("option-{t_at}");
                    row_base(SharedString::from(format!("chat-effort-menu-{}", t.label)), is_keyed || open)
                        .relative()
                        .py(px(4.))
                        .child(
                            canvas(
                                move |b, _, _| {
                                    placed.borrow_mut().insert(key.clone(), b);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                        .child(two_line(t.label, t.value_label()))
                        .child(::ui::Icon::new("chevron-right").size_px(px(14.)).color(muted))
                        .on_click(click)
                        .into_any_element()
                }
                ColumnRow::Share => {
                    let tip = format!(
                        "Each message tells {} which notes, PDFs and books are open, and where you are in them. Contents are only sent for notes you attach.",
                        dock.agent
                    );
                    row_base("chat-effort-share".into(), is_keyed)
                        .py(px(4.))
                        .child(two_line("Share what’s open", if dock.share { "On".into() } else { "Off".into() }))
                        .child(::ui::Switch::new("chat-share-workspace").with_size(::ui::Size::Sm).checked(dock.share).on_change({
                            let click = click.clone();
                            move |_, window, cx| click(&ClickEvent::default(), window, cx)
                        }))
                        .tooltip({
                            let preview = dock.share_preview.clone();
                            move |window, cx| {
                                let tip = ::ui::Tip::new(tip.clone());
                                match &preview {
                                    Some(preview) => tip.detail(preview.clone()).build(window, cx),
                                    None => tip.build(window, cx),
                                }
                            }
                        })
                        .on_click(click)
                        .into_any_element()
                }
            };
            body = body.child(element);
        }
        div()
            .id("chat-effort-column")
            .flex()
            .flex_col()
            .min_h_0()
            .bg(hover.opacity(0.45))
            // Stacked, only as tall as its rows, up to 200 px (it scrolls past that).
            .when(dock.stacked, |d| d.w_full().max_h(px(200.)).border_t_1())
            .when(!dock.stacked, |d| d.flex_none().w(px(192.)).h_full().border_l_1())
            .border_color(edge)
            .child(header)
            .child(body)
    }

    /// The footer under both columns (T3's `ComposerPickerFooter`): fast
    /// mode one click away, permissions one menu deeper.
    fn render_footer(&self, dock: &Dock, cx: &mut Context<Self>) -> Div {
        let u = *::ui::colors(cx);
        let (_, _, fast) = column_parts(&dock.traits);
        let picker = cx.entity().downgrade();
        let speed = fast.map(|t| {
            let (picker, t) = (picker.clone(), t.clone());
            ::ui::Segmented::new("chat-speed")
                .with_size(::ui::Size::Sm)
                .segment("Standard")
                .segment(::ui::Segment::new("Fast").icon("zap"))
                .selected(if t.value == "on" { 1 } else { 0 })
                .on_change(move |index, _, cx| {
                    let patch = t.patch(if *index == 1 { "on" } else { "off" });
                    let _ = picker.update(cx, |_, cx| cx.emit(PickerEvent::Configure(patch)));
                })
        });
        let open = matches!(self.submenu, Some((Submenu::Permissions, _)));
        let icon = match dock.mode {
            RuntimeMode::ApprovalRequired => "lock",
            RuntimeMode::AutoAcceptEdits => "pen-line",
            RuntimeMode::Auto => "sparkles",
            RuntimeMode::FullAccess => "shield-off",
        };
        let permissions = ::ui::Button::new("chat-picker-permissions")
            .ghost()
            .xsmall()
            .icon(icon)
            .label(dock.mode.label())
            .trailing_icon("chevron-up")
            .open(open)
            .tab_stop(false)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if matches!(this.submenu, Some((Submenu::Permissions, _))) {
                    this.submenu = None;
                    cx.notify();
                } else {
                    this.open_permissions(cx);
                }
            }));
        let placed = self.placed.clone();
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .border_t_1()
            .border_color(u.floating_edge())
            .bg(u.floating_hover().opacity(0.45))
            .children(speed)
            .child(
                div()
                    .ml_auto()
                    .relative()
                    .child(
                        canvas(
                            move |b, _, _| {
                                placed.borrow_mut().insert("permissions".into(), b);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(permissions),
            )
    }

    /// The open submenu, inside the picker so a press in it isn't outside
    /// the picker: a select's choices over the list beside its row, or the
    /// permissions above the footer's button.
    fn render_submenu(&self, dock: &Dock, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, highlight) = self.submenu?;
        let rows = self.submenu_rows(menu, dock);
        let placed = self.placed.borrow();
        let root = *placed.get("root")?;
        let picker = cx.entity().downgrade();
        let mut list = ::ui::Panel::popover().w(px(if menu == Submenu::Permissions { 264. } else { 224. }));
        if menu == Submenu::Permissions {
            list = list.child(::ui::menu_label("Permissions", cx));
        }
        for (index, (label, description, checked, patch)) in rows.into_iter().enumerate() {
            let picker = picker.clone();
            let row = ::ui::MenuRow::new(SharedString::from(format!("chat-picker-submenu-{index}")), label)
                .checked(checked)
                .active(index == highlight)
                .on_click(move |_, _, cx| {
                    let patch = patch.clone();
                    let _ = picker.update(cx, |this, cx| {
                        this.submenu = None;
                        cx.emit(PickerEvent::Configure(patch));
                        cx.notify();
                    });
                });
            list = list.child(match description {
                Some(description) => row.description(description).into_any_element(),
                None => row.into_any_element(),
            });
        }
        // A press inside it stays inside: the picker's own press closes submenus.
        let at = div().absolute().occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let at = match menu {
            // Beside its row, over the list (T3 opens it on the column's
            // right, outside the popup; here it must stay inside).
            Submenu::Option(t) => {
                let row = placed.get(&format!("option-{t}"))?;
                at.top(row.top() - root.top()).right(root.right() - row.left() + px(6.))
            }
            // Above the footer's button, its right edges lined up (T3: side top, align end).
            Submenu::Permissions => {
                let button = placed.get("permissions")?;
                at.bottom(root.bottom() - button.top() + px(4.)).right(root.right() - button.right())
            }
        };
        Some(at.child(list).into_any_element())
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
            (
                c[Var::NoteText],
                c[Var::NoteMuted],
                u.floating_edge(),
                u.floating_hover(),
                u.floating_selected(),
                c[Var::Accent],
                c[Var::Warning],
                u.floating(),
            )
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
                rail_button(
                    format!("chat-model-rail-{}", provider.key()).into(),
                    self.section == Section::Provider(provider) && !searching,
                    unavailable,
                )
                .child(provider_icon(provider, 18., if self.section == Section::Provider(provider) { text } else { muted }))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.show_section(Some(provider), cx);
                    ui::focus_input(&this.search, window, cx);
                })),
            );
        }
        // The search field and the list.
        let search = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(38.))
            .px(px(12.))
            .border_b_1()
            .border_color(border)
            .child(::ui::Icon::new("search").size(::ui::IconSize::Sm).color(muted))
            .child(self.search.clone());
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
        let empty = |message: String| {
            ::ui::StyledExt::text_style(div().px(px(14.)).py(px(18.)), ::ui::Type::Small).text_color(muted).child(message)
        };
        let list = if let Some(message) = unavailable {
            empty(message).into_any_element()
        } else if rows.is_empty() {
            empty(if self.section == Section::Favorites && !searching {
                "Star a model to keep it here.".into()
            } else {
                "No models found".into()
            })
            .into_any_element()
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
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(text)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(model.label.clone()),
                            )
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
                            .child(if starred {
                                ::ui::Icon::filled("star").size_px(px(13.)).color(warning)
                            } else {
                                ::ui::Icon::new("star").size_px(px(13.)).color(muted)
                            })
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
        let dock = self.dock(cx);
        let stacked = dock.as_ref().is_some_and(|d| d.stacked);
        let lists = div()
            .id("chat-model-picker")
            .key_context("ChatModelPicker")
            .flex()
            .flex_row()
            .when(dock.is_none(), |d| d.size_full())
            .when(dock.is_some() && !stacked, |d| d.flex_none().w(px(360.)).h_full())
            .when(stacked, |d| d.w_full().h(px(224.)))
            .on_action(cx.listener(|this, _: &PickModel1, _, cx| {
                this.jump(0, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel2, _, cx| {
                this.jump(1, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel3, _, cx| {
                this.jump(2, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel4, _, cx| {
                this.jump(3, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel5, _, cx| {
                this.jump(4, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel6, _, cx| {
                this.jump(5, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel7, _, cx| {
                this.jump(6, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel8, _, cx| {
                this.jump(7, cx);
            }))
            .on_action(cx.listener(|this, _: &PickModel9, _, cx| {
                this.jump(8, cx);
            }))
            .child(rail)
            .child(div().flex_1().min_w_0().flex().flex_col().child(search).child(list));
        let Some(dock) = dock else {
            return ::ui::Panel::popover().p_0().w(px(360.)).h(px(346.)).flex_row().text_size(px(13.)).child(lists).into_any_element();
        };
        // Docked (T3's `ProviderModelPicker` with `effortColumn` and
        // `footer`): one fixed height, so a model with more options never
        // resizes it; it stays open until Escape or a press outside.
        let column = self.render_column(&dock, cx);
        let footer = self.render_footer(&dock, cx);
        let submenu = self.render_submenu(&dock, cx);
        let placed = self.placed.clone();
        let resized = self.on_resize.clone();
        let picker = cx.entity().downgrade();
        let width = if stacked { dock.max_width.min(360.) } else { 552. };
        use ::ui::press::PressOutside as _;
        div()
            .id("chat-model-picker-docked")
            .relative()
            .close_on_press_outside("chat-model-picker", move |_, _, cx| {
                let _ = picker.update(cx, |this, cx| {
                    if this.open {
                        this.open = false;
                        cx.emit(PickerEvent::Dismiss);
                        cx.notify();
                    }
                });
            })
            // A press anywhere else in the picker closes an open submenu
            // (not one on the row or button that opened it: that toggles).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let Some((menu, _)) = this.submenu else { return };
                    let opener = match menu {
                        Submenu::Option(t) => format!("option-{t}"),
                        Submenu::Permissions => "permissions".into(),
                    };
                    if !this.placed.borrow().get(&opener).is_some_and(|b| b.contains(&event.position)) {
                        this.submenu = None;
                        cx.notify();
                    }
                }),
            )
            .child(
                ::ui::Panel::popover()
                    .p_0()
                    .w(px(width))
                    .flex_col()
                    .text_size(px(13.))
                    .child(
                        canvas(
                            move |b, _, cx| {
                                let before = placed.borrow_mut().insert("root".into(), b);
                                if before.map(|o| o.size.height) != Some(b.size.height)
                                    && let Some(resized) = resized.clone()
                                {
                                    cx.defer(move |cx| resized(cx));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(
                        div()
                            .flex()
                            .when(stacked, |d| d.flex_col())
                            .when(!stacked, |d| d.flex_row().h(px(346.)))
                            .child(lists)
                            .child(column),
                    )
                    .child(footer),
            )
            .children(submenu)
            .into_any_element()
    }
}
