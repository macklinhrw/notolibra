//! Settings → Code's controls (`src/code/CodeSettings.tsx`): the Code folder
//! (a field and Save folder, as `.settings-inbox`), and the language
//! servers: each one's name and languages, whether it was found (and
//! where), and the command that installs it.

use ::ui::{InputEvent, InputState};
use gpui_kit::*;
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
    let _c = *::ui::colors(cx);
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
        .child(::ui::Field::new("Code folder").control(::ui::TextField::new(&form.field).leading_icon("folder")))
        .child(
            div().flex().justify_end().child(
                ::ui::Button::new("code-folder-save")
                    .label("Save folder")
                    .outline()
                    .small()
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
    let c = *::ui::colors(cx);
    let Some(vault) = crate::appearance::vault(cx).map(std::path::Path::to_owned) else {
        return div().into_any_element();
    };
    if !super::service::enabled(cx) {
        return div().text_size(px(12.)).text_color(c.muted_foreground).child("Off: no language servers run.").into_any_element();
    }
    let Some(servers) = super::service::servers(&vault, cx, |cx| cx.refresh_windows()) else {
        return div().text_size(px(12.)).text_color(c.muted_foreground).child("Looking for language servers…").into_any_element();
    };
    let mono = SharedString::from(crate::code::MONO);
    // Which server each language uses, for files and for notebooks (any
    // language more than one server serves gets these rows).
    let mut choosers = div().w(px(330.)).flex().flex_col().gap(px(8.)).pb(px(10.));
    let choices = code_lsp::ServerChoices::parse(&crate::appearance::settings(cx).code_servers);
    let mut languages: Vec<&'static str> = Vec::new();
    for server in &servers {
        for language in server.languages {
            if !languages.contains(language) && servers.iter().filter(|s| s.languages.contains(language)).count() > 1 {
                languages.push(language);
            }
        }
    }
    for language in languages {
        let candidates: Vec<&code_lsp::ServerInfo> = servers.iter().filter(|s| s.languages.contains(&language)).collect();
        let automatic = candidates.iter().find(|s| s.available).or(candidates.first()).map(|s| s.name).unwrap_or("none");
        for surface in code_lsp::Surface::ALL {
            let named = choices.0.get(&format!("{language}{}", surface.suffix())).cloned();
            let mut labels = vec![match surface {
                code_lsp::Surface::File => format!("Automatic ({automatic})"),
                code_lsp::Surface::Notebook => "Same as files".to_owned(),
            }];
            labels.extend(candidates.iter().map(|s| if s.available { s.name.to_owned() } else { format!("{} · not installed", s.name) }));
            let selected = named.as_deref().and_then(|id| candidates.iter().position(|s| s.id == id)).map_or(0, |i| i + 1);
            let ids: Vec<&'static str> = candidates.iter().map(|s| s.id).collect();
            let language_name = code_model::language(language).name;
            choosers = choosers.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div().flex_1().text_size(px(12.5)).text_color(c.foreground).child(format!("{language_name} {}", surface.label())),
                    )
                    .child(
                        ::ui::Select::new(SharedString::from(format!("code-server-{language}{}", surface.suffix())))
                            .options(labels)
                            .selected(Some(selected))
                            .small()
                            .w(px(190.))
                            .on_change(move |index: &usize, _, cx| {
                                let mut choices = code_lsp::ServerChoices::parse(&crate::appearance::settings(cx).code_servers);
                                choices.set(language, surface, index.checked_sub(1).and_then(|i| ids.get(i).copied()));
                                if let Err(error) = crate::appearance::save("codeServers", SettingValue::Text(choices.text()), cx) {
                                    log::warn!("code: cannot save the language server choice: {error}");
                                }
                                cx.refresh_windows();
                            }),
                    ),
            );
        }
    }
    // `.code-servers`: in the row's control column.
    let mut table = div().w(px(330.)).flex().flex_col().text_size(px(12.5)).text_color(c.foreground);
    for server in servers {
        let languages = server.languages.iter().map(|id| code_model::language(id).name).collect::<Vec<_>>().join(", ");
        let found = if server.available {
            div().text_color(c.foreground).child(if server.bundled { "Built in" } else { "Found" })
        } else {
            div().text_color(c.warning).child("Not installed")
        };
        let code = |text: String| {
            div()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(c.muted_foreground)
                .font_family(mono.clone())
                .text_size(px(11.))
                .line_height(px(16.5))
                .child(text)
        };
        let mut details = div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).child(found);
        if let Some(path) = &server.path {
            details = details.child(code(path.display().to_string()));
        }
        if !server.available
            && let Some(install) = server.install
        {
            details = details.child(code(install.to_owned()));
        }
        table =
            table.child(
                div()
                    .flex()
                    .py(px(6.))
                    .border_t_1()
                    .border_color(c.border)
                    .child(div().w(relative(0.38)).flex_none().font_weight(FontWeight::MEDIUM).child(server.name).child(
                        div().text_color(c.muted_foreground).font_weight(FontWeight::NORMAL).text_size(px(12.5 / 1.2)).child(languages),
                    ))
                    .child(details),
            );
    }
    div().flex().flex_col().child(choosers).child(table).into_any_element()
}
