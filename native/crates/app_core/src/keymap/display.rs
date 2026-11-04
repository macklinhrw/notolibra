//! Keys the canvases read in their own handlers, listed but never bound
//! ([`super::Layer::Display`]; docs/keymaps.md → Canvases): the Artboard's
//! PureRef action registry (`artboard::actions::ACTIONS`, remappable in
//! its own editor) and the Drawing's tldraw tool letters
//! (`drawing::editor::TOOL_KEYS`). They are generated from those tables,
//! so Settings → Hotkeys, `?` and which-key can't drift from what the
//! canvases do. Binding them would put a second copy of each key in front
//! of the canvases' handlers, which keep their modes (crop, draw, text
//! editing, tool lock) and their own remapping.

use super::Group::{Artboard, Drawing};
use super::{Action, Bind, Layer};
use std::sync::OnceLock;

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
            f if f.len() > 1 && f.starts_with('F') && f[1..].parse::<u8>().is_ok() => return Some(format!("{out}{}", f.to_ascii_lowercase())),
            _ => return None,
        }
        .to_owned()
    };
    Some(out + &key)
}

/// `select-all` → `SelectAll`.
fn camel(id: &str) -> String {
    id.split(['-', '_']).map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
    }).collect()
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn shown(id: String, title: &'static str, group: super::Group, context: &'static str, keys: Vec<String>) -> Action {
    let binds = keys.into_iter().map(|k| Bind { keys: leak(k), context: Some(context), layer: Layer::Display }).collect();
    Action { id: leak(id), action: "", title, group, context: Some(context), binds, palette: false }
}

/// The display-only entries, made once.
pub fn entries() -> Vec<Action> {
    static ENTRIES: OnceLock<Vec<Action>> = OnceLock::new();
    ENTRIES
        .get_or_init(|| {
            let mut out = Vec::new();
            for action in artboard::actions::ACTIONS {
                let keys: Vec<String> = action.keys.iter().filter_map(|k| gpui_keys(k)).collect();
                if keys.is_empty() {
                    continue;
                }
                out.push(shown(format!("board::{}", camel(action.id)), action.label, Artboard, "Artboard", keys));
            }
            // One entry per tool; a tool with several letters lists them all.
            let mut tools: Vec<(&'static str, Vec<String>)> = Vec::new();
            for (key, _, title) in drawing::editor::TOOL_KEYS {
                match tools.iter_mut().find(|(t, _)| t == title) {
                    Some((_, keys)) => keys.push((*key).to_owned()),
                    None => tools.push((title, vec![(*key).to_owned()])),
                }
            }
            for (title, keys) in tools {
                out.push(shown(format!("drawing::{}", camel(&title.to_ascii_lowercase().replace(['(', ')'], "").replace(' ', "-"))), title, Drawing, "DrawingCanvas", keys));
            }
            out
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::{entries, gpui_keys};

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
