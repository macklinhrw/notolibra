//! Settings → Code's controls (`src/code/CodeSettings.tsx`): the Code folder
//! (a field and Save folder, as `.settings-inbox`), and the language
//! servers: each one's name and languages, whether it was found (and
//! where), and the command that installs it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use note_model::palette::Var;
use note_model::settings::SettingValue;

/// The Code folder field, kept across renders of the dialog.
struct FolderForm {
    field: Entity<InputState>,
    saved: String,
    _subscription: Subscription,
}

struct Forms {
    folder: Option<FolderForm>,
}

impl Global for Forms {}

/// `CodeFolderSetting`: the folder field and Save folder (disabled until it
/// differs from the saved value).
pub fn folder_control(window: &mut Window, cx: &mut App) -> AnyElement {
    if !cx.has_global::<Forms>() {
        cx.set_global(Forms { folder: None });
    }
    let saved = crate::appearance::settings(cx).code_folder.clone();
    let stale = cx.global::<Forms>().folder.as_ref().is_none_or(|form| form.saved != saved);
    if stale {
        let field = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Vault root if empty");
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
        cx.global_mut::<Forms>().folder = Some(FolderForm { field, saved: saved.clone(), _subscription: subscription });
    }
    let c = crate::appearance::colors(cx).clone();
    let form = cx.global::<Forms>().folder.as_ref().expect("made above");
    let value = form.field.read(cx).value().to_string();
    let unchanged = value.trim() == saved;
    div()
        .flex()
        .flex_col()
        .items_stretch()
        .gap(px(8.))
        .w(px(210.))
        // `PathPicker`'s label above its field.
        .child(div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.)).text_color(c[Var::Text]).child("Code folder")).child(Input::new(&form.field).bg(c[Var::Window]).px(px(11.)).text_size(px(13.))))
        .child(
            div().flex().justify_end().child(
                Button::new("code-folder-save")
                    .label("Save folder")
                    .small()
                    .ghost()
                    .text_size(px(12.))
                    .disabled(unchanged)
                    .on_click(|_, _, cx| save_folder(cx)),
            ),
        )
        .into_any_element()
}

fn save_folder(cx: &mut App) {
    let Some(value) = cx.global::<Forms>().folder.as_ref().map(|form| form.field.read(cx).value().to_string()) else { return };
    let folder = value.trim().trim_matches('/').to_owned();
    if let Err(error) = crate::appearance::save("codeFolder", SettingValue::Text(folder), cx) {
        log::warn!("code: cannot save the Code folder: {error}");
    }
    cx.refresh_windows();
}

/// `LanguageServerSettings`: found ones show where; missing ones the
/// command that installs them.
pub fn servers_control(cx: &mut App) -> AnyElement {
    let c = crate::appearance::colors(cx).clone();
    let Some(vault) = crate::appearance::vault(cx).map(std::path::Path::to_owned) else {
        return div().into_any_element();
    };
    let Some(servers) = super::service::servers(&vault, cx, |cx| cx.refresh_windows()) else {
        return div().text_size(px(12.)).text_color(c[Var::Muted]).child("Looking for language servers…").into_any_element();
    };
    let mono = SharedString::from(crate::code::MONO);
    // `.code-servers`: in the row's control column.
    let mut table = div().w(px(330.)).flex().flex_col().text_size(px(12.5)).text_color(c[Var::Text]);
    for server in servers {
        let languages = server.languages.iter().map(|id| code_model::language(id).name).collect::<Vec<_>>().join(", ");
        let found = if server.available {
            div().text_color(c[Var::Text]).child(if server.bundled { "Built in" } else { "Found" })
        } else {
            div().text_color(c[Var::Warning]).child("Not installed")
        };
        let code = |text: String| div().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(c[Var::Muted]).font_family(mono.clone()).text_size(px(11.)).line_height(px(16.5)).child(text);
        let mut details = div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(found);
        if let Some(path) = &server.path {
            details = details.child(code(path.display().to_string()));
        }
        if !server.available
            && let Some(install) = server.install
        {
            details = details.child(code(install.to_owned()));
        }
        table = table.child(
            div()
                .flex()
                .py(px(6.))
                .border_t_1()
                .border_color(c[Var::Border])
                .child(div().w(relative(0.38)).flex_none().font_weight(FontWeight::MEDIUM).child(server.name).child(div().text_color(c[Var::Muted]).font_weight(FontWeight::NORMAL).text_size(px(12.5 / 1.2)).child(languages)))
                .child(details),
        );
    }
    table.into_any_element()
}
