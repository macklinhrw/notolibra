//! Settings → Web pages: the home page, the search engine, what a new tab
//! opens, browsing history and importing (`settings_dialog` hosts them).
//! Keys starting with `browser` are saved here, app-wide, in the browser
//! data store's settings (never the vault's).
//!
//! The home page, search engine and new-tab choice are the native app's own
//! (the Electron app has no browser). Macklin, October 20, 2026: "for the
//! default webpage it should be google, and in settings let me configure it
//! as well -- also the search engine should use google, but option to
//! change to duckduckgo", and the tab strip's + "right click … dropdown
//! swap to directly opening a new webpage instead".

use crate::settings_rows::{Category, Control, Row};
use gpui_kit::{prelude::FluentBuilder as _, *};
use note_model::settings::SettingValue;

/// The home page when none is set.
pub const DEFAULT_HOME: &str = "https://www.google.com/";

/// The page new web pages open (`home-page`; Google unless set).
pub fn home_page() -> String {
    super::store()
        .setting("home-page")
        .ok()
        .flatten()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_HOME.to_owned())
}

/// A typed home page as an address: a bare host gets `https://`.
pub fn home_address(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() || text.contains("://") || text.starts_with("about:") { text.to_owned() } else { format!("https://{text}") }
}

fn set_home_page(text: &str) {
    if let Err(error) = super::store().set_setting("home-page", &home_address(text)) {
        log::warn!("browser settings: {error}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchEngine {
    Google,
    DuckDuckGo,
}

/// Where the address bar sends what isn't an address (`search-engine`; Google unless set).
pub fn search_engine() -> SearchEngine {
    match super::store().setting("search-engine").ok().flatten().as_deref() {
        Some("duckduckgo") => SearchEngine::DuckDuckGo,
        _ => SearchEngine::Google,
    }
}

/// A search for `query` with the chosen engine.
pub fn search_url(query: &str) -> String {
    search_url_with(search_engine(), query)
}

pub fn search_url_with(engine: SearchEngine, query: &str) -> String {
    let query: String = url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
    match engine {
        SearchEngine::Google => format!("https://www.google.com/search?q={query}"),
        SearchEngine::DuckDuckGo => format!("https://duckduckgo.com/?q={query}"),
    }
}

/// Whether a new tab (the tab strip's +, ⌘T) opens the address bar
/// (`workspace::address_bar`; it opened the home page until October 20,
/// 2026) rather than the Applets launcher (`new-tab`; the launcher unless set).
pub fn new_tab_opens_page() -> bool {
    super::store().setting("new-tab").ok().flatten().as_deref() == Some("page")
}

pub fn set_new_tab_opens_page(page: bool) {
    if let Err(error) = super::store().set_setting("new-tab", if page { "page" } else { "launcher" }) {
        log::warn!("browser settings: {error}");
    }
}

/// Vim mode's passthrough list (`vim-passthrough`): sites whose own keys
/// win, as typed (hosts or address prefixes, separated by spaces, commas or
/// lines; Vimium's excluded URLs). Read through
/// `browser_pane::vim::passthrough_sites`, which keeps it in memory.
pub fn vim_passthrough_text() -> String {
    super::store().setting("vim-passthrough").ok().flatten().unwrap_or_default()
}

fn set_vim_passthrough(text: &str) {
    let text = crate::browser_pane::split_sites(text).join(" ");
    if let Err(error) = super::store().set_setting("vim-passthrough", &text) {
        log::warn!("browser settings: {error}");
    }
    crate::browser_pane::sites_changed(&text);
}

/// The home page, search engine and new tabs: the first rows of Web pages.
pub fn start_rows() -> Vec<Row> {
    vec![
        Row {
            id: "browser-home-page",
            category: Category::WebPages,
            title: "Home page",
            description: "The page a new web page opens: from a new tab, the launcher’s Web page, or a workspace’s first page.".into(),
            control: Control::Browsing("home-page"),
        },
        Row {
            id: "browser-search-engine",
            category: Category::WebPages,
            title: "Search engine",
            description: "What the address bar searches with when you type words rather than an address.".into(),
            control: Control::Select {
                key: "browserSearchEngine",
                options: vec![("google", "Google"), ("duckduckgo", "DuckDuckGo")],
                current: if search_engine() == SearchEngine::DuckDuckGo { "duckduckgo" } else { "google" },
            },
        },
        Row {
            id: "browser-new-tab",
            category: Category::WebPages,
            title: "New tabs open",
            description: "What the + beside a pane’s tabs and ⌘T open. Right-click the + to switch.".into(),
            control: Control::Select { key: "browserNewTab", options: vec![("launcher", "Applets"), ("page", "Address bar")], current: if new_tab_opens_page() { "page" } else { "launcher" } },
        },
        Row {
            id: "browser-vim-passthrough",
            category: Category::WebPages,
            title: "Pages that keep their keys",
            description: "In Vim mode, pages on these sites start in passthrough: every key goes to the page until Esc, for sites with keyboard controls of their own (docs, design tools, games). Hosts or addresses, separated by spaces: docs.google.com figma.com mail.google.com/mail. Elsewhere, i passes keys through.".into(),
            control: Control::Browsing("vim-passthrough"),
        },
    ]
}

/// History and importing, after dark mode's rows.
pub fn rows() -> Vec<Row> {
    vec![
        Row {
            id: "browser-history",
            category: Category::WebPages,
            title: "Remember browsing history",
            description: "Pages you visit are kept for History (⇧⌘H) and the address bar’s suggestions. Off, nothing new is recorded; what’s there stays until you clear it.".into(),
            control: Control::Toggle { key: "browserRecordHistory", value: super::store().records_history() },
        },
        Row {
            id: "browser-clear-history",
            category: Category::WebPages,
            title: "Clear history",
            description: "Remove the last hour, today or all of your browsing history. Bookmarks stay.".into(),
            control: Control::Browsing("clear-history"),
        },
        Row {
            id: "browser-bookmarks-folder",
            category: Category::WebPages,
            title: "Web bookmarks folder",
            description: "Bookmarks are notes: the star and imports put them here, with a folder for each bookmark folder. Any note with a web address in its url property is a bookmark, wherever it is.".into(),
            control: Control::Browsing("bookmarks-folder"),
        },
        Row {
            id: "browser-import",
            category: Category::WebPages,
            title: "Import from another browser",
            description: "Bring over bookmarks, history and open tabs from Zen, Firefox and other Firefox-based browsers. The browser can stay open, and importing again adds only what’s new.".into(),
            control: Control::Browsing("import"),
        },
    ]
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would replace the standard one.
    use super::{SearchEngine, home_address, search_url_with};

    #[test]
    fn searches_and_home_addresses() {
        assert_eq!(search_url_with(SearchEngine::Google, " rust & gpui "), "https://www.google.com/search?q=rust+%26+gpui");
        assert_eq!(search_url_with(SearchEngine::DuckDuckGo, "c# tips"), "https://duckduckgo.com/?q=c%23+tips");
        assert_eq!(home_address("example.com"), "https://example.com");
        assert_eq!(home_address(" https://www.google.com/ "), "https://www.google.com/");
    }
}

/// Saves a `browser…` key; whether it was one.
pub fn save(key: &str, value: &SettingValue) -> bool {
    match (key, value) {
        ("browserRecordHistory", SettingValue::Bool(on)) => {
            if let Err(error) = super::store().set_records_history(*on) {
                log::warn!("history: {error}");
            }
            true
        }
        ("browserSearchEngine", SettingValue::Id(id)) => {
            if let Err(error) = super::store().set_setting("search-engine", if *id == "duckduckgo" { "duckduckgo" } else { "google" }) {
                log::warn!("browser settings: {error}");
            }
            true
        }
        ("browserNewTab", SettingValue::Id(id)) => {
            set_new_tab_opens_page(*id == "page");
            true
        }
        _ => key.starts_with("browser"),
    }
}

/// The folder field, kept across the dialog's renders (as Settings → Code's).
struct FolderForm {
    field: Entity<gpui_kit::component::input::InputState>,
    saved: String,
    _subscription: Subscription,
}

struct Forms(Option<FolderForm>);

impl Global for Forms {}

/// The home page field, kept across the dialog's renders.
struct HomeForm(Option<FolderForm>);

impl Global for HomeForm {}

/// The passthrough list's field and the text it was made with, kept across
/// the dialog's renders.
struct PassthroughForm(Option<(Entity<::ui::TextInput>, String)>);

impl Global for PassthroughForm {}

/// The passthrough list: a field and Save, app-wide.
fn passthrough_control(window: &mut Window, cx: &mut App) -> AnyElement {
    let saved = vim_passthrough_text();
    let stale = cx.try_global::<PassthroughForm>().and_then(|f| f.0.as_ref()).is_none_or(|(_, made)| *made != saved);
    if stale {
        let field = cx.new(|cx| {
            let mut field = ::ui::TextInput::new("docs.google.com figma.com", &saved, window, cx, |_, _, cx| cx.refresh_windows());
            field.on_key(|key, _, cx| {
                if matches!(key, ::ui::InputKey::Enter { .. }) {
                    save_passthrough(cx);
                    return true;
                }
                false
            });
            field
        });
        cx.set_global(PassthroughForm(Some((field, saved.clone()))));
    }
    let Some((field, _)) = cx.global::<PassthroughForm>().0.clone() else { return div().into_any_element() };
    let unchanged = crate::browser_pane::split_sites(&field.read(cx).text(cx)).join(" ") == saved;
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w(px(240.))
        .child(::ui::TextField::input(&field).leading_icon("keyboard"))
        .child(
            div().flex().justify_end().child(
                ::ui::Button::new("vim-passthrough-save")
                    .label("Save")
                    .secondary()
                    .small()
                    .disabled(unchanged)
                    .on_click(|_, _, cx| save_passthrough(cx)),
            ),
        )
        .into_any_element()
}

fn save_passthrough(cx: &mut App) {
    let Some(text) = cx.try_global::<PassthroughForm>().and_then(|f| f.0.as_ref()).map(|(field, _)| field.read(cx).text(cx)) else {
        return;
    };
    set_vim_passthrough(&text);
    cx.refresh_windows();
}

/// The home page: a field and Save, app-wide.
fn home_control(window: &mut Window, cx: &mut App) -> AnyElement {
    use gpui_kit::component::input::{InputEvent, InputState};
    let saved = home_page();
    let stale = cx.try_global::<HomeForm>().and_then(|f| f.0.as_ref()).is_none_or(|form| form.saved != saved);
    if stale {
        let field = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(DEFAULT_HOME);
            state.set_value(saved.clone(), window, cx);
            state
        });
        let subscription = cx.subscribe(&field, |_, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.refresh_windows();
            }
            if matches!(event, InputEvent::PressEnter { .. }) {
                save_home(cx);
            }
        });
        cx.set_global(HomeForm(Some(FolderForm { field, saved: saved.clone(), _subscription: subscription })));
    }
    let form = cx.global::<HomeForm>().0.as_ref().expect("made above");
    let value = form.field.read(cx).value().to_string();
    let unchanged = home_address(&value) == saved || value.trim().is_empty();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w(px(240.))
        .child(::ui::TextField::new(&form.field).leading_icon("house"))
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(4.))
                .when(saved != DEFAULT_HOME, |row| {
                    row.child(::ui::Button::new("home-page-reset").label("Use Google").ghost().small().on_click(|_, _, cx| {
                        set_home_page(DEFAULT_HOME);
                        cx.refresh_windows();
                    }))
                })
                .child(
                    ::ui::Button::new("home-page-save")
                        .label("Save")
                        .secondary()
                        .small()
                        .disabled(unchanged)
                        .on_click(|_, _, cx| save_home(cx)),
                ),
        )
        .into_any_element()
}

fn save_home(cx: &mut App) {
    let Some(value) = cx.try_global::<HomeForm>().and_then(|f| f.0.as_ref()).map(|form| form.field.read(cx).value().to_string()) else {
        return;
    };
    if !value.trim().is_empty() {
        set_home_page(&value);
    }
    cx.refresh_windows();
}

/// The Web bookmarks folder: a field and Save folder, saved to the vault's
/// settings (`webBookmarksFolder`, `Web bookmarks` when empty).
fn folder_control(window: &mut Window, cx: &mut App) -> AnyElement {
    use gpui_kit::component::input::{InputEvent, InputState};
    let Some(root) = crate::appearance::vault(cx).map(std::path::Path::to_owned) else { return div().into_any_element() };
    let saved = browser_data::bookmark_notes::bookmarks_folder(&root);
    let stale = cx.try_global::<Forms>().and_then(|f| f.0.as_ref()).is_none_or(|form| form.saved != saved);
    if stale {
        let field = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(browser_data::bookmark_notes::DEFAULT_FOLDER);
            state.set_value(saved.clone(), window, cx);
            state
        });
        let subscription = cx.subscribe(&field, |_, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.refresh_windows();
            }
            if matches!(event, InputEvent::PressEnter { .. }) {
                save_folder(cx);
            }
        });
        cx.set_global(Forms(Some(FolderForm { field, saved: saved.clone(), _subscription: subscription })));
    }
    let form = cx.global::<Forms>().0.as_ref().expect("made above");
    let value = form.field.read(cx).value().to_string();
    let unchanged = value.trim().trim_matches('/') == saved;
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w(px(240.))
        .child(::ui::TextField::new(&form.field).leading_icon("folder"))
        .child(
            div().flex().justify_end().child(
                ::ui::Button::new("bookmarks-folder-save")
                    .label("Save folder")
                    .secondary()
                    .small()
                    .disabled(unchanged)
                    .on_click(|_, _, cx| save_folder(cx)),
            ),
        )
        .into_any_element()
}

fn save_folder(cx: &mut App) {
    let Some(value) = cx.try_global::<Forms>().and_then(|f| f.0.as_ref()).map(|form| form.field.read(cx).value().to_string()) else {
        return;
    };
    let folder = value.trim().trim_matches('/').to_owned();
    if let Err(error) = crate::appearance::save(browser_data::bookmark_notes::FOLDER_SETTING, SettingValue::Text(folder), cx) {
        log::warn!("bookmarks: cannot save the folder: {error}");
    }
    cx.refresh_windows();
}

/// A row's button.
pub fn control(id: &str, close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
    let close = std::rc::Rc::new(close);
    match id {
        "clear-history" => ::ui::Button::new("settings-clear-history")
            .label("Clear…")
            .outline()
            .small()
            .on_click(move |_, window, cx| {
                close(window, cx);
                super::history_view::open_clear_dialog(window, cx);
            })
            .into_any_element(),
        "bookmarks-folder" => folder_control(window, cx),
        "home-page" => home_control(window, cx),
        "vim-passthrough" => passthrough_control(window, cx),
        "import" => ::ui::Button::new("settings-import-browser")
            .label("Import…")
            .icon("download")
            .outline()
            .small()
            .on_click(move |_, window, cx| {
                close(window, cx);
                // The workspace opens the import dialog (`browsing_host`).
                window.dispatch_action(Box::new(super::ImportBrowserData), cx);
            })
            .into_any_element(),
        _ => div().into_any_element(),
    }
}
