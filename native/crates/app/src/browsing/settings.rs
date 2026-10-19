//! Settings → Web pages: browsing history and importing (`settings_dialog`
//! hosts them). Keys starting with `browser` are saved here, app-wide, in
//! the browser data store's settings (never the vault's).

use crate::settings_dialog::{Category, Control, Row};
use gpui_kit::*;
use note_model::settings::SettingValue;

/// The rows, after dark mode's.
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

/// Saves a `browser…` key; whether it was one.
pub fn save(key: &str, value: &SettingValue) -> bool {
    match (key, value) {
        ("browserRecordHistory", SettingValue::Bool(on)) => {
            if let Err(error) = super::store().set_records_history(*on) {
                log::warn!("history: {error}");
            }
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

/// The Web bookmarks folder: a field and Save folder, saved to the vault's
/// settings (`webBookmarksFolder`, `Web bookmarks` when empty).
fn folder_control(window: &mut Window, cx: &mut App) -> AnyElement {
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::input::{Input, InputEvent, InputState};
    use gpui_kit::component::{Disableable as _, Sizable as _};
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
    let c = crate::appearance::colors(cx).clone();
    let form = cx.global::<Forms>().0.as_ref().expect("made above");
    let value = form.field.read(cx).value().to_string();
    let unchanged = value.trim().trim_matches('/') == saved;
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .w(px(210.))
        .child(Input::new(&form.field).bg(c[note_model::palette::Var::Window]).px(px(11.)).text_size(px(13.)))
        .child(div().flex().justify_end().child(Button::new("bookmarks-folder-save").label("Save folder").small().ghost().text_size(px(12.)).disabled(unchanged).on_click(|_, _, cx| save_folder(cx))))
        .into_any_element()
}

fn save_folder(cx: &mut App) {
    let Some(value) = cx.try_global::<Forms>().and_then(|f| f.0.as_ref()).map(|form| form.field.read(cx).value().to_string()) else { return };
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
        "clear-history" => super::ui::outlined("settings-clear-history", "Clear…", cx)
            .on_click(move |_, window, cx| {
                close(window, cx);
                super::history_view::open_clear_dialog(window, cx);
            })
            .into_any_element(),
        "bookmarks-folder" => folder_control(window, cx),
        "import" => super::ui::outlined("settings-import-browser", "Import…", cx)
            .on_click(move |_, window, cx| {
                close(window, cx);
                if let Some(workspace) = super::workspace() {
                    super::import_dialog::open(workspace, window, cx);
                }
            })
            .into_any_element(),
        _ => div().into_any_element(),
    }
}
