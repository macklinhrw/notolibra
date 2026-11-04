//! The vault's settings, applied live: the colour theme, the note
//! typography and the editor settings of `<vault>/.second-brain/settings.md`,
//! as the Electron app reads them (`note_model::settings`) and colours with
//! them (`note_model::palette`).
//!
//! [`Appearance`] is a gpui global. The note pane's 1.5 s watch calls
//! [`reload`], so a change saved by the Electron app or by hand applies
//! within that time; the Settings dialog (`crate::settings_dialog`) saves
//! through [`save`], the way the Electron dialog does. A change replaces the global and redraws
//! every window: views read their colours from it as they render, and each
//! editor (which caches laid-out lines) observes it and lays out again,
//! keeping its text, selection and history.

use gpui_kit::{App, Global, Hsla, Rgba};
use note_model::palette::{Color, Palette, ThemeId, Var};
use note_model::settings::{SettingValue, Settings, read_settings, set_property};
use std::ops::Index;
use std::path::{Path, PathBuf};

pub fn hsla(color: Color) -> Hsla {
    Rgba { r: color.r, g: color.g, b: color.b, a: color.a }.into()
}

/// A theme's palette as gpui colours. Index by the CSS variable
/// (`colors[Var::NoteLink]`); the accessors apply the fallbacks the CSS
/// writes where a variable may be unset.
#[derive(Clone)]
pub struct Colors {
    palette: Palette,
    values: Vec<Hsla>,
}

impl Colors {
    pub fn new(theme: ThemeId) -> Colors {
        let palette = Palette::new(theme);
        let values = Var::ALL.iter().map(|&var| palette.get(var).map_or(gpui_kit::transparent_black(), hsla)).collect();
        Colors { palette, values }
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn heading(&self, level: u8) -> Hsla {
        hsla(self.palette.heading(level))
    }

    pub fn editor_text(&self) -> Hsla {
        hsla(self.palette.editor_text())
    }

    pub fn code_text(&self) -> Hsla {
        hsla(self.palette.code_text())
    }

    pub fn strong(&self) -> Option<Hsla> {
        self.palette.strong().map(hsla)
    }

    pub fn italic(&self) -> Option<Hsla> {
        self.palette.italic().map(hsla)
    }

    pub fn selection_text(&self) -> Hsla {
        hsla(self.palette.selection_text())
    }

    pub fn syntax_comment(&self) -> Hsla {
        hsla(self.palette.syntax_comment())
    }

    pub fn button_background(&self) -> Hsla {
        hsla(self.palette.button_background())
    }

    pub fn button_hover(&self) -> Hsla {
        hsla(self.palette.button_hover())
    }

    pub fn list_guide(&self, indentation_guides: bool) -> Hsla {
        hsla(self.palette.list_guide(indentation_guides))
    }
}

impl Index<Var> for Colors {
    type Output = Hsla;

    /// Unset variables read as transparent; use an accessor for those.
    fn index(&self, var: Var) -> &Hsla {
        &self.values[var as usize]
    }
}

pub struct Appearance {
    pub settings: Settings,
    pub colors: Colors,
    vault: Option<PathBuf>,
    /// The settings file's text as last read (empty when missing), so the
    /// watch parses only changes.
    seen: Option<String>,
}

impl Global for Appearance {}

/// The current appearance; the defaults before [`init`].
pub fn get(cx: &App) -> &Appearance {
    cx.global::<Appearance>()
}

pub fn colors(cx: &App) -> &Colors {
    &get(cx).colors
}

pub fn settings(cx: &App) -> &Settings {
    &get(cx).settings
}

/// Reads the vault's settings and applies them before the first window.
pub fn init(vault: &Path, cx: &mut App) {
    let settings = Settings::default();
    cx.set_global(Appearance { colors: Colors::new(settings.theme), settings, vault: Some(vault.to_owned()), seen: None });
    reload(cx);
    crate::embeddings::sync(cx);
    crate::app_theme::init(cx);
    install_menus(cx);
}

/// Another vault opened (`crate::vaults`): its settings replace the last
/// vault's, or the defaults when it has none. Unreadable or invalid ones
/// give the defaults too, rather than keeping the other vault's look.
pub fn switch_vault(vault: &Path, cx: &mut App) {
    let appearance = cx.global_mut::<Appearance>();
    appearance.vault = Some(vault.to_owned());
    appearance.seen = None;
    let read = settings_text(vault).and_then(|text| read_settings(&text).map(|settings| (text, settings)));
    match read {
        Ok((text, settings)) => {
            cx.global_mut::<Appearance>().seen = Some(text);
            apply(settings, cx);
        }
        Err(error) => {
            log::warn!("appearance: {error} Using the default settings.");
            apply(Settings::default(), cx);
        }
    }
    crate::embeddings::sync(cx);
}

fn settings_path(vault: &Path) -> PathBuf {
    vault.join(".second-brain").join("settings.md")
}

/// `settingsText`: the file's text, empty when it doesn't exist. The
/// folder and the file must not be symbolic links.
fn settings_text(vault: &Path) -> Result<String, String> {
    let dir = vault.join(".second-brain");
    for path in [&dir, &settings_path(vault)] {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!("{} cannot be a symbolic link.", path.display()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
        }
    }
    std::fs::read_to_string(settings_path(vault)).map_err(|error| format!("Cannot read the settings: {error}"))
}

/// Picks up a change to the settings file. Unreadable or invalid settings
/// keep the current appearance (the Electron app refuses them as a whole).
pub fn reload(cx: &mut App) {
    let Some(vault) = get(cx).vault.clone() else { return };
    let text = match settings_text(&vault) {
        Ok(text) => text,
        Err(error) => {
            log::warn!("appearance: {error}");
            return;
        }
    };
    if get(cx).seen.as_deref() == Some(text.as_str()) {
        return;
    }
    cx.global_mut::<Appearance>().seen = Some(text.clone());
    match read_settings(&text) {
        Ok(settings) => apply(settings, cx),
        Err(error) => log::warn!("appearance: .second-brain/settings.md: {error} Keeping the current appearance."),
    }
}

/// Makes `settings` current and redraws, if anything changed.
fn apply(settings: Settings, cx: &mut App) {
    let appearance = cx.global::<Appearance>();
    if appearance.settings == settings {
        return;
    }
    let theme_changed = appearance.settings.theme != settings.theme;
    log::info!(
        "appearance: theme {}, {} {}px/{}, measure {:?}, guides {}",
        settings.theme.id(),
        settings.font_family.id(),
        settings.font_size,
        settings.line_height,
        settings.measure(),
        settings.indentation_guides
    );
    let appearance = cx.global_mut::<Appearance>();
    if theme_changed {
        appearance.colors = Colors::new(settings.theme);
    }
    appearance.settings = settings;
    if theme_changed {
        crate::app_theme::apply(cx);
    }
    crate::embeddings::sync(cx);
    cx.refresh_windows();
}

/// Saves `theme` as the vault's colour theme (see [`save`]).
pub fn choose_theme(theme: ThemeId, cx: &mut App) -> Result<(), String> {
    save("theme", SettingValue::Id(theme.id()), cx)
}

/// The open vault's folder.
pub fn vault(cx: &App) -> Option<&Path> {
    get(cx).vault.as_deref()
}

/// Saves one setting as the Electron Settings dialog does
/// (`configureSettings` with a one-key patch), then applies it: the
/// frontmatter's property is set (`note_model::settings::set_property`,
/// with the schema's validation), the text goes to a temporary file beside
/// it and is renamed into place, and the save is refused if the file
/// changed since it was read. The error is the message the dialog shows.
pub fn save(key: &str, value: SettingValue, cx: &mut App) -> Result<(), String> {
    save_with(|old| set_property(old, key, &value), cx)
}

/// [`save`] for several keys at once (Notes & templates' Save note
/// settings): `patch` turns the file's text into the new text.
pub fn save_with(patch: impl FnOnce(&str) -> Result<String, String>, cx: &mut App) -> Result<(), String> {
    let vault = get(cx).vault.clone().ok_or("No vault is open.")?;
    let old = settings_text(&vault)?;
    let text = patch(&old)?;
    let settings = read_settings(&text)?;
    let dir = vault.join(".second-brain");
    std::fs::create_dir_all(&dir).map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
    let mut id = [0u8; 8];
    let _ = getrandom::fill(&mut id);
    let temporary = dir.join(format!("settings-{}.tmp", id.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    let result = (|| {
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("Cannot save the settings: {error}"))?;
        file.write_all(text.as_bytes()).map_err(|error| format!("Cannot save the settings: {error}"))?;
        drop(file);
        if settings_text(&vault)? != old {
            return Err("Settings changed outside the app. Try saving again.".to_owned());
        }
        std::fs::rename(&temporary, settings_path(&vault)).map_err(|error| format!("Cannot save the settings: {error}"))
    })();
    let _ = std::fs::remove_file(&temporary);
    result?;
    cx.global_mut::<Appearance>().seen = Some(text);
    apply(settings, cx);
    Ok(())
}

gpui_kit::actions!(appearance, [OpenSettings, OpenVault, Quit]);

/// The macOS menus: the app menu's Settings… (⌘,) and Quit, and File's
/// Open Vault… (`OpenVault`, handled by the workspace in main.rs). Electron
/// keeps Open vault in the Workspace views menu only, which is easy to miss.
/// Installed again once every key is bound (`main`): AppKit takes each
/// item's shortcut from the keymap as it is when the menus are set.
pub fn install_menus(cx: &mut App) {
    use gpui_kit::{Menu, MenuItem};
    cx.set_menus([
        Menu::new("Notolibra").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Quit Notolibra", Quit),
        ]),
        Menu::new("File").items([MenuItem::action("Open Vault…", OpenVault)]),
    ]
    .into_iter()
    // View's Zen Mode (`crate::workspace::zen`; AppKit adds Enter Full Screen).
    .chain(crate::workspace::zen::menus())
    // History and Bookmarks (`crate::browsing`).
    .chain(crate::browsing::menus()));
}

/// ⌘Q: code files with unsaved edits ask first (Save, Don't Save; Cancel
/// and Escape keep the app open), as VS Code does.
fn quit(cx: &mut App) {
    let unsaved = crate::code::service::unsaved(cx);
    let window = cx.active_window().or_else(|| cx.windows().into_iter().next());
    let (Some(window), false) = (window, unsaved.is_empty()) else {
        cx.quit();
        return;
    };
    let title = match unsaved.as_slice() {
        [one] => format!("Save changes to “{one}” before quitting?"),
        many => format!("Save changes to {} files before quitting?", many.len()),
    };
    let description = if unsaved.len() > 1 { format!("{}. Your changes are lost if you don't save them.", unsaved.join(", ")) } else { "Your changes are lost if you don't save them.".to_owned() };
    let question = ui::Confirm::new("quit-unsaved", title).description(description).confirm("Save").cancel("Don't Save").keep("Cancel").on_cancel(|_, cx| {
        crate::code::service::discard_on_quit();
        cx.quit();
    });
    let _ = window.update(cx, |_, window, cx| {
        ui::confirm(window, cx, question, |_, cx| match crate::code::service::flush_all(cx) {
            Ok(()) => cx.quit(),
            Err(error) => log::warn!("quit: a code file could not be saved, so the app stays open: {error}"),
        });
    });
}

/// Registers the menu's actions (once, at startup; their keys are in
/// `crate::keymap`).
pub fn register_actions(cx: &mut App) {
    crate::settings_dialog::register(cx);
    cx.on_action(|_: &OpenSettings, cx| crate::settings_dialog::open(cx));
    cx.on_action(|_: &Quit, cx| quit(cx));
}
