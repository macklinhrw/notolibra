//! Keys the canvases read in their own handlers, listed but never bound
//! ([`super::Layer::Display`]; docs/keymaps.md → Canvases): the Artboard's
//! PureRef action registry (`artboard::actions::ACTIONS`, remappable in
//! its own editor) and the Drawing's tldraw tool letters
//! (`drawing::editor::TOOL_KEYS`). They are generated from those tables,
//! so Settings → Hotkeys, `?` and which-key can't drift from what the
//! canvases do: each applet hands its table to [`board`] or [`tools`] and
//! [`add`]s the entries at startup (`applet_artboard`'s and
//! `applet_drawing`'s `register_keys`), so `app_core` needn't depend on
//! their model crates. Binding them would put a second copy of each key in front
//! of the canvases' handlers, which keep their modes (crop, draw, text
//! editing, tool lock) and their own remapping.

use super::Group::{Artboard, Drawing};
use super::{Action, Bind, Layer};
use std::sync::Mutex;

/// `Mod+Shift+KeyZ` (the Artboard's form) in gpui's form, `cmd-shift-z`;
/// `None` for a key gpui has no name for.
pub fn gpui_keys(binding: &str) -> Option<String> {
    let parts: Vec<&str> = binding.split('+').collect();
    let (code, mods) = parts.split_last()?;
    let mut out = String::new();
    for (name, gpui) in [("Ctrl", "ctrl-"), ("Alt", "alt-"), ("Shift", "shift-"), ("Mod", "cmd-")] {
        if mods.contains(&name) {
            out.push_str(gpui);
        }
    }
    let key = if let Some(letter) = code.strip_prefix("Key") {
        letter.to_ascii_lowercase()
    } else if let Some(digit) = code.strip_prefix("Digit") {
        digit.to_owned()
    } else {
        match *code {
            "ArrowUp" => "up",
            "ArrowDown" => "down",
            "ArrowLeft" => "left",
            "ArrowRight" => "right",
            "Backspace" => "backspace",
            "Delete" => "delete",
            "Escape" => "escape",
            "Enter" => "enter",
            "Space" => "space",
            "Tab" => "tab",
            "Equal" => "=",
            "Minus" => "-",
            "Slash" => "/",
            "Backslash" => "\\",
            "BracketLeft" => "[",
            "BracketRight" => "]",
            "Comma" => ",",
            "Period" => ".",
            "Semicolon" => ";",
            "Quote" => "'",
            "Backquote" => "`",
            "Home" => "home",
            "End" => "end",
            "PageUp" => "pageup",
            "PageDown" => "pagedown",
            f if f.len() > 1 && f.starts_with('F') && f[1..].parse::<u8>().is_ok() => {
                return Some(format!("{out}{}", f.to_ascii_lowercase()));
            }
            _ => return None,
        }
        .to_owned()
    };
    Some(out + &key)
}

/// `select-all` → `SelectAll`.
fn camel(id: &str) -> String {
    id.split(['-', '_'])
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect()
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn shown(id: String, title: &'static str, group: super::Group, context: &'static str, keys: Vec<String>) -> Action {
    let binds = keys.into_iter().map(|k| Bind { keys: leak(k), context: Some(context), layer: Layer::Display }).collect();
    Action { id: leak(id), action: "", title, group, context: Some(context), binds, palette: false }
}

/// The display-only entries for the Artboard's actions with a key (`id`,
/// `label`, PureRef keys: `artboard::actions::ACTIONS`).
pub fn board(actions: impl IntoIterator<Item = (&'static str, &'static str, &'static [&'static str])>) -> Vec<Action> {
    let mut out = Vec::new();
    for (id, label, keys) in actions {
        let keys: Vec<String> = keys.iter().filter_map(|k| gpui_keys(k)).collect();
        if keys.is_empty() {
            continue;
        }
        out.push(shown(format!("board::{}", camel(id)), label, Artboard, "Artboard", keys));
    }
    out
}

/// The display-only entries for the Drawing's tool letters (`key`, tool
/// title: `drawing::editor::TOOL_KEYS`): one entry per tool; a tool with
/// several letters lists them all.
pub fn tools(letters: impl IntoIterator<Item = (&'static str, &'static str)>) -> Vec<Action> {
    let mut tools: Vec<(&'static str, Vec<String>)> = Vec::new();
    for (key, title) in letters {
        match tools.iter_mut().find(|(t, _)| *t == title) {
            Some((_, keys)) => keys.push(key.to_owned()),
            None => tools.push((title, vec![key.to_owned()])),
        }
    }
    tools
        .into_iter()
        .map(|(title, keys)| {
            shown(
                format!("drawing::{}", camel(&title.to_ascii_lowercase().replace(['(', ')'], "").replace(' ', "-"))),
                title,
                Drawing,
                "DrawingCanvas",
                keys,
            )
        })
        .collect()
}

/// The entries applets added, by source, in the order they were added.
static ADDED: Mutex<Vec<(&'static str, Vec<Action>)>> = Mutex::new(Vec::new());

/// Lists an applet's own keys (its `init`, before `keymap::init` builds the
/// registry); adding a `source` again replaces its entries.
pub fn add(source: &'static str, entries: Vec<Action>) {
    let mut added = ADDED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match added.iter_mut().find(|(name, _)| *name == source) {
        Some((_, old)) => *old = entries,
        None => added.push((source, entries)),
    }
}

/// The display-only entries the applets added.
pub fn entries() -> Vec<Action> {
    // Unit tests have no applets to add them; they add the same tables.
    #[cfg(test)]
    tests::add_canvases();
    ADDED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().flat_map(|(_, entries)| entries.iter().cloned()).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::{add, board, entries, gpui_keys, tools};

    /// What `applet_artboard` and `applet_drawing` add at startup.
    pub fn add_canvases() {
        add("artboard", board(artboard::actions::ACTIONS.iter().map(|a| (a.id, a.label, a.keys))));
        add("drawing", tools(drawing::editor::TOOL_KEYS.iter().map(|(key, _, title)| (*key, *title))));
    }

    #[test]
    fn pureref_keys_read_as_gpui_keys() {
        assert_eq!(gpui_keys("Mod+Shift+KeyZ").as_deref(), Some("shift-cmd-z"));
        assert_eq!(gpui_keys("Mod+Alt+ArrowLeft").as_deref(), Some("alt-cmd-left"));
        assert_eq!(gpui_keys("Digit1").as_deref(), Some("1"));
        assert_eq!(gpui_keys("Shift+Slash").as_deref(), Some("shift-/"));
        assert_eq!(gpui_keys("Mod+Wheel"), None);
    }

    #[test]
    fn every_board_action_with_a_key_and_every_tool_letter_is_listed() {
        let entries = entries();
        let board = artboard::actions::ACTIONS.iter().filter(|a| a.keys.iter().any(|k| gpui_keys(k).is_some())).count();
        assert_eq!(entries.iter().filter(|e| e.context == Some("Artboard")).count(), board);
        let letters: usize = entries.iter().filter(|e| e.context == Some("DrawingCanvas")).map(|e| e.binds.len()).sum();
        assert_eq!(letters, drawing::editor::TOOL_KEYS.len());
        assert!(entries.iter().all(|e| e.display_only() && !e.palette));
    }
}
