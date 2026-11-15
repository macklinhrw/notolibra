//! The app's menus and app-level actions: Settings…, Quit (asking first
//! about unsaved code files) and the menus each part of the app adds. Kept
//! in the app crate, which knows every part.

use crate::appearance::{OpenSettings, OpenVault, Quit};
use gpui_kit::*;

/// The macOS menus: the app menu's Settings… (⌘,) and Quit, and File's
/// Open Vault… (`OpenVault`, handled by the workspace in main.rs). Electron
/// keeps Open vault in the Workspace views menu only, which is easy to miss.
/// Installed again once every key is bound (`main`): AppKit takes each
/// item's shortcut from the keymap as it is when the menus are set.
pub fn install_menus(cx: &mut App) {
    use gpui_kit::{Menu, MenuItem};
    cx.set_menus(
        [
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
        .chain(crate::browsing::menus()),
    );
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
    let description = if unsaved.len() > 1 {
        format!("{}. Your changes are lost if you don't save them.", unsaved.join(", "))
    } else {
        "Your changes are lost if you don't save them.".to_owned()
    };
    let question =
        ui::Confirm::new("quit-unsaved", title).description(description).confirm("Save").cancel("Don't Save").keep("Cancel").on_cancel(
            |_, cx| {
                crate::code::service::discard_on_quit();
                cx.quit();
            },
        );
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
    // ⌘? and `?`: the keys that work where focus is, as Hotkeys lists them.
    cx.on_action(|_: &crate::keymap::KeysHere, cx| {
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let contexts = window.context_stack();
                crate::settings_dialog::open_keys_here(contexts, window, cx);
            });
        });
    });
}
