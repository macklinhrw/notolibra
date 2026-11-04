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
use note_model::palette::Var;
use std::path::Path;

/// Provider marks from T3 Code (apps/web/src/components/Icons.tsx, upstream
/// 5cc99e1, MIT), as the Electron chat draws them: OpenAI for Codex,
/// Claude's spark in its own colour. Served by `icons::Assets` under
/// `provider-icons/`.
pub const OPENAI_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="100 100 411 411"><path fill="#000" fill-rule="evenodd" clip-rule="evenodd" d="M252.794 108.802C289.191 99.0484 326.265 110.305 351.148 135.135C385.113 126.072 422.85 134.862 449.492 161.505C476.136 188.149 484.925 225.888 475.862 259.85V259.854C500.696 284.735 511.95 321.81 502.198 358.207C492.447 394.602 464.161 421.084 430.215 430.217C421.083 464.162 394.603 492.448 358.206 502.199C321.812 511.951 284.734 500.693 259.852 475.864C225.887 484.927 188.15 476.137 161.507 449.495C134.864 422.851 126.073 385.111 135.136 351.149C110.304 326.266 99.0496 289.192 108.801 252.795C118.552 216.4 146.84 189.918 180.784 180.785C189.917 146.841 216.396 118.553 252.794 108.802ZM374.292 407.145C374.292 411.271 372.092 415.086 368.517 417.148L283.723 466.102C302.487 480.585 327.555 486.459 352.217 479.852C386.997 470.532 410.068 439.312 410.555 405.006V317.717C410.555 315.08 409.125 312.621 406.843 311.303L374.292 292.509V407.145ZM251.868 415.897C248.296 417.959 243.893 417.959 240.317 415.897L155.526 366.942C152.366 390.436 159.811 415.08 177.866 433.136H177.863C203.325 458.594 241.896 462.962 271.85 446.232L347.449 402.586C349.735 401.268 351.148 398.8 351.148 396.163V358.579L251.868 415.897ZM368.602 220.628C366.319 219.309 363.474 219.318 361.191 220.637L328.641 239.431L427.921 296.749C431.496 298.811 433.697 302.627 433.697 306.752V404.661C455.622 395.654 473.244 376.881 479.851 352.218C489.169 317.442 473.668 281.85 444.201 264.274L368.602 220.628ZM177.303 206.34C155.377 215.348 137.756 234.122 131.148 258.783C121.832 293.561 137.331 329.153 166.799 346.727L242.398 390.373C244.68 391.692 247.525 391.684 249.807 390.366L282.357 371.572L183.078 314.253C179.504 312.189 177.303 308.375 177.303 304.251V206.34ZM259.849 279.145V331.858L305.5 358.213L351.15 331.858V279.145L305.5 252.789L259.849 279.145ZM327.276 144.9C308.512 130.418 283.445 124.543 258.782 131.15C224.002 140.471 200.931 171.691 200.445 205.995V293.286C200.445 295.923 201.875 298.381 204.158 299.7L236.707 318.493V203.856C236.707 199.731 238.909 195.916 242.483 193.853L327.276 144.9ZM433.137 177.867C407.675 152.407 369.103 148.038 339.149 164.769L263.55 208.415C261.265 209.734 259.852 212.202 259.852 214.838V252.423L359.132 195.105C362.703 193.041 367.108 193.041 370.682 195.105L455.473 244.06C458.635 220.567 451.189 195.922 433.135 177.867H433.137Z"/></svg>"##;
pub const CLAUDE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 257"><path fill="#000" d="m50.228 170.321 50.357-28.257.843-2.463-.843-1.361h-2.462l-8.426-.518-28.775-.778-24.952-1.037-24.175-1.296-6.092-1.297L0 125.796l.583-3.759 5.12-3.434 7.324.648 16.202 1.101 24.304 1.685 17.629 1.037 26.118 2.722h4.148l.583-1.685-1.426-1.037-1.101-1.037-25.147-17.045-27.22-18.017-14.258-10.37-7.713-5.25-3.888-4.925-1.685-10.758 7-7.713 9.397.649 2.398.648 9.527 7.323 20.35 15.75L94.817 91.9l3.889 3.24 1.555-1.102.195-.777-1.75-2.917-14.453-26.118-15.425-26.572-6.87-11.018-1.814-6.61c-.648-2.723-1.102-4.991-1.102-7.778l7.972-10.823L71.42 0 82.05 1.426l4.472 3.888 6.61 15.101 10.694 23.786 16.591 32.34 4.861 9.592 2.592 8.879.973 2.722h1.685v-1.556l1.36-18.211 2.528-22.36 2.463-28.776.843-8.1 4.018-9.722 7.971-5.25 6.222 2.981 5.12 7.324-.713 4.73-3.046 19.768-5.962 30.98-3.889 20.739h2.268l2.593-2.593 10.499-13.934 17.628-22.036 7.778-8.749 9.073-9.657 5.833-4.601h11.018l8.1 12.055-3.628 12.443-11.342 14.388-9.398 12.184-13.48 18.147-8.426 14.518.778 1.166 2.01-.194 30.46-6.481 16.462-2.982 19.637-3.37 8.88 4.148.971 4.213-3.5 8.62-20.998 5.184-24.628 4.926-36.682 8.685-.454.324.519.648 16.526 1.555 7.065.389h17.304l32.21 2.398 8.426 5.574 5.055 6.805-.843 5.184-12.962 6.611-17.498-4.148-40.83-9.721-14-3.5h-1.944v1.167l11.666 11.406 21.387 19.314 26.767 24.887 1.36 6.157-3.434 4.86-3.63-.518-23.526-17.693-9.073-7.972-20.545-17.304h-1.36v1.814l4.73 6.935 25.017 37.59 1.296 11.536-1.814 3.76-6.481 2.268-7.13-1.297-14.647-20.544-15.1-23.138-12.185-20.739-1.49.843-7.194 77.448-3.37 3.953-7.778 2.981-6.48-4.925-3.436-7.972 3.435-15.749 4.148-20.544 3.37-16.333 3.046-20.285 1.815-6.74-.13-.454-1.49.194-15.295 20.999-23.267 31.433-18.406 19.702-4.407 1.75-7.648-3.954.713-7.064 4.277-6.286 25.47-32.405 15.36-20.092 9.917-11.6-.065-1.686h-.583L44.07 198.125l-12.055 1.555-5.185-4.86.648-7.972 2.463-2.593 20.35-13.999-.064.065Z"/></svg>"##;

/// The asset `icons::Assets` serves for `provider-icons/<name>.svg`.
pub fn provider_svg(name: &str) -> Option<&'static str> {
    match name {
        "codex.svg" => Some(OPENAI_SVG),
        "claude.svg" => Some(CLAUDE_SVG),
        _ => None,
    }
}

/// A provider's mark at `size` px: Claude in its orange (#d97757), Codex in `color`.
pub fn provider_icon(provider: ProviderId, size: f32, color: Hsla) -> Svg {
    let color = match provider {
        ProviderId::Claude => rgb(0xd97757).into(),
        ProviderId::Codex => color,
    };
    svg().path(SharedString::from(format!("provider-icons/{}.svg", provider.key()))).size(px(size)).flex_none().text_color(color)
}

/// The composer's model trigger (`.chat-model-trigger`): the provider's mark, the model and a chevron.
pub fn trigger(provider: ProviderId, label: String, cx: &App) -> Stateful<Div> {
    let c = crate::appearance::colors(cx);
    let (muted, hover) = (c[Var::NoteMuted], c[Var::Hover]);
    div()
        .id("chat-model")
        .flex()
        .items_center()
        .gap(px(5.))
        .h(px(28.))
        .px(px(7.))
        .rounded(px(7.))
        .text_size(px(12.))
        .text_color(muted)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(provider_icon(provider, 14., c[Var::NoteText]))
        .child(div().max_w(px(140.)).overflow_hidden().text_ellipsis().child(label))
        .child(::ui::Icon::new("chevron-down").size_px(px(13.)).color(muted))
}

/// The traits trigger (`.chat-traits-trigger`): the chosen values joined by
/// dots, a bolt for fast mode; the sliders when the model has no traits.
pub fn traits_trigger(traits: &[Trait], cx: &App) -> Stateful<Div> {
    let c = crate::appearance::colors(cx);
    let (muted, hover, warning) = (c[Var::NoteMuted], c[Var::Hover], c[Var::Warning]);
    let label = chat_model::models::traits_label(traits);
    let fast = traits.iter().any(|t| t.kind == TraitKind::Fast && t.value == "on");
    let base = div().id("chat-settings").flex().items_center().h(px(28.)).rounded(px(7.)).cursor_pointer().hover(move |s| s.bg(hover));
    if label.is_empty() && !fast {
        return base.justify_center().w(px(28.)).child(::ui::Icon::new("sliders-horizontal").color(muted));
    }
    base.gap(px(4.))
        .px(px(7.))
        .text_size(px(12.))
        .text_color(muted)
        .whitespace_nowrap()
        .when(fast, |d| d.child(::ui::Icon::filled("zap").size_px(px(13.)).color(warning)))
        .child(div().max_w(px(140.)).overflow_hidden().text_ellipsis().child(if label.is_empty() { "Settings".to_owned() } else { label }))
        .child(::ui::Icon::new("chevron-down").size_px(px(13.)).color(muted))
}

/// The traits menu's choices (a heading per trait, then its choices, the
/// chosen one checked) as `ui` menu rows, for a popover outside the
/// composer (Settings → Text generation's effort). `pick` gets the change;
/// each choice's bounds go to `drawn` by its id, for verification runs.
pub fn trait_rows(prefix: &'static str, traits: &[Trait], drawn: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>, cx: &App, pick: impl Fn(SettingsPatch, &mut Window, &mut App) + Clone + 'static) -> Vec<AnyElement> {
    let muted = ::ui::colors(cx).muted_foreground;
    let mut rows = Vec::new();
    for (at, t) in traits.iter().enumerate() {
        rows.push(div().px(px(8.)).pt(px(6.)).pb(px(2.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(t.label).into_any_element());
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
pub fn provider_notice(provider: ProviderId, status: &ProviderStatus, cx: &App) -> Option<AnyElement> {
    let c = crate::appearance::colors(cx);
    let name = provider.name();
    let (title, body) = match (status.state, provider) {
        (ProviderState::Ready, _) => {
            let message = status.message.clone()?;
            return Some(div().mb(px(8.)).px(px(4.)).flex().items_start().gap(px(6.)).text_size(px(12.)).text_color(c[Var::NoteMuted]).child(::ui::Icon::new("info").size_px(px(13.)).color(c[Var::NoteMuted])).child(div().flex_1().min_w_0().child(message)).into_any_element());
        }
        (ProviderState::Checking, ProviderId::Codex) => ("Checking Codex…".to_owned(), "Looking for the Codex CLI on this computer.".to_owned()),
        (ProviderState::Checking, ProviderId::Claude) => ("Checking Claude Code…".to_owned(), "Looking for Claude Code on this computer.".to_owned()),
        (ProviderState::Missing, ProviderId::Codex) => ("Codex isn’t installed".to_owned(), "Chat uses the Codex CLI on this computer. Install it (for example `npm install -g @openai/codex`), then check again.".to_owned()),
        (ProviderState::Missing, ProviderId::Claude) => ("Claude Code isn’t installed".to_owned(), "Chat uses Claude Code on this computer. Install it (for example `npm install -g @anthropic-ai/claude-code`), then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Codex) => ("Sign in to Codex".to_owned(), "Run `codex login` in a terminal, then check again.".to_owned()),
        (ProviderState::Unauthenticated, ProviderId::Claude) => ("Sign in to Claude Code".to_owned(), "Run `claude` in a terminal and sign in, then check again.".to_owned()),
        (ProviderState::Error, _) => (format!("{name} is unavailable"), status.message.clone().unwrap_or_else(|| format!("{name} did not respond."))),
    };
    Some(
        div()
            .mb(px(8.))
            .p(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(c[Var::Border])
            .bg(c[Var::Pane])
            .text_size(px(13.))
            .child(div().flex().items_center().gap(px(6.)).font_weight(FontWeight::SEMIBOLD).text_color(c[Var::NoteText]).child(provider_icon(provider, 14., c[Var::NoteText])).child(title))
            .child(div().mt(px(4.)).text_color(c[Var::NoteMuted]).child(body))
            .into_any_element(),
    )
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

/// What a text generation choice is for (Settings → Text generation, after
/// T3 Code `125b61954`'s `textGenerationModelSelection` and its per-feature
/// override): titles and other generated text, or note suggestions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextFeature {
    /// Chat titles, Learn's lesson titles and other generated text.
    Text,
    /// Note suggestions: the text generation model unless they have their own.
    Suggestions,
}

impl TextFeature {
    pub fn key(self) -> &'static str {
        match self {
            TextFeature::Text => "text",
            TextFeature::Suggestions => "suggestions",
        }
    }

    /// The file it is kept in, beside the new-chat model's.
    fn file(self) -> &'static str {
        match self {
            TextFeature::Text => "chat-text-generation-model.json",
            TextFeature::Suggestions => "chat-note-suggestions-model.json",
        }
    }
}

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
    /// The chat's provider and model, and whether its provider is fixed.
    provider: ProviderId,
    model: Option<String>,
    locked: bool,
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
        ModelPicker { hub, search, open: false, query: String::new(), section: Section::Provider(ProviderId::Codex), highlight: 0, favorites: read_favorites(), provider: ProviderId::Codex, model: None, locked: false }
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
        ProviderId::ALL
            .into_iter()
            .flat_map(|provider| service.status(provider).models.iter().map(move |m| (provider, m.clone())))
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
            return div().id("chat-model-picker");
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
        let empty = |message: String| div().px(px(14.)).py(px(18.)).text_size(px(12.5)).text_color(muted).child(message);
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
                let detail = format!("{}{}", provider.name(), if model.is_default { " · Default" } else { "" });
                let id = model.id.clone();
                let row = div()
                    .id(SharedString::from(format!("chat-model-{index}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(10.))
                    .pr(px(6.))
                    .py(px(6.))
                    .rounded(px(7.))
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(text).whitespace_nowrap().overflow_hidden().text_ellipsis().child(model.label.clone()))
                            .child(div().flex().items_center().gap(px(5.)).text_size(px(11.5)).text_color(muted).child(provider_icon(provider, 11., muted)).child(detail)),
                    )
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
        div()
            .id("chat-model-picker")
            .w(px(360.))
            .h(px(346.))
            .flex()
            .flex_row()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(surface)
            .shadow_lg()
            .text_size(px(13.))
            .font_family(::ui::FONT)
            .occlude()
            .child(rail)
            .child(div().flex_1().min_w_0().flex().flex_col().child(search).child(list))
    }
}
