//! The user's `keymap.json`, in Zed's shape (docs/keymaps.md): a list of
//! sections, each a `context` (a gpui predicate; none for the whole
//! window) and `bindings` from keys to a registry id, or `null` to unbind:
//!
//! ```json
//! [
//!   { "context": "PaneWorkspace", "bindings": { "cmd-k": "palette::Open", "ctrl-alt-e": null } },
//!   { "mode": "vim", "bindings": { "ctrl-w h": "pane::FocusLeft" } }
//! ]
//! ```
//!
//! `mode` (`"regular"` or `"vim"`) is this app's addition: a section with
//! one applies in that mode only. `//` comments are allowed, as Zed allows
//! them. A mistake leaves out only its own binding and is reported, naming
//! what is supported and where it is documented.

use super::Registry;
use super::keys;

/// One section.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub context: Option<String>,
    pub mode: Option<super::Mode>,
    /// Keys and the id they run; `None` unbinds them.
    pub bindings: Vec<(String, Option<String>)>,
}

/// The file as read: its sections and its mistakes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserKeymap {
    pub sections: Vec<Section>,
    pub errors: Vec<String>,
}

/// Where the format is documented, for error messages.
pub const DOCS: &str = "docs/keymaps.md → keymap.json (the ids are listed in Settings → Hotkeys)";

/// A new file's contents.
pub const STARTER: &str = r#"// Notolibra's keymap, in Zed's keymap.json shape. Each section has an
// optional "context" (a gpui context such as "PaneWorkspace" or
// "NotolibraEditor"; none means the whole window), an optional "mode"
// ("regular" or "vim") and "bindings" from keys to an action id, or null
// to unbind a key. Action ids are listed in Settings → Hotkeys; the format
// is described in docs/keymaps.md. Run "Reload keymap" from the Commands
// palette (⌘P) after saving.
[
  // { "context": "PaneWorkspace", "bindings": { "cmd-k": "palette::Open" } }
]
"#;

/// Reads `text`; never fails as a whole unless it isn't a JSON list.
pub fn parse(text: &str, registry: &Registry) -> UserKeymap {
    let mut out = UserKeymap::default();
    let value: serde_json::Value = match serde_json::from_str(&strip_comments(text)) {
        Ok(value) => value,
        Err(error) => {
            out.errors.push(format!("keymap.json is not valid JSON ({error}). It is a list of sections, [{{ \"context\": \"…\", \"bindings\": {{ \"cmd-k\": \"palette::Open\" }} }}]; see {DOCS}."));
            return out;
        }
    };
    let Some(list) = value.as_array() else {
        out.errors.push(format!("keymap.json must be a list of sections, [{{ \"bindings\": {{ … }} }}]; see {DOCS}."));
        return out;
    };
    for (index, entry) in list.iter().enumerate() {
        let at = format!("section {}", index + 1);
        let Some(object) = entry.as_object() else {
            out.errors.push(format!("{at} is not an object with \"bindings\"; see {DOCS}."));
            continue;
        };
        let mut section = Section::default();
        for (field, value) in object {
            match field.as_str() {
                "context" => match value.as_str() {
                    Some(context) if context.trim().is_empty() => {}
                    Some(context) => match gpui_kit::KeyBindingContextPredicate::parse(context) {
                        Ok(_) => section.context = Some(context.to_owned()),
                        Err(error) => out.errors.push(format!("{at}: the context “{context}” isn't a gpui context predicate ({error}); write names such as PaneWorkspace, joined with &&, ||, ! and >; see {DOCS}.")),
                    },
                    None => out.errors.push(format!("{at}: \"context\" must be a string.")),
                },
                "mode" => match value.as_str().and_then(super::Mode::from_id) {
                    Some(mode) => section.mode = Some(mode),
                    None => out.errors.push(format!("{at}: \"mode\" must be \"regular\" or \"vim\".")),
                },
                "bindings" => {}
                // Zed's own fields that change nothing here.
                "use_key_equivalents" | "unbind" => {}
                other => out.errors.push(format!("{at}: unknown field “{other}”; a section has \"context\", \"mode\" and \"bindings\" ({DOCS}).")),
            }
        }
        let Some(bindings) = object.get("bindings").and_then(|b| b.as_object()) else {
            out.errors.push(format!("{at} has no \"bindings\" object; see {DOCS}."));
            continue;
        };
        for (key, target) in bindings {
            if let Err(why) = keys::check(key) {
                out.errors.push(format!("{at}: {why}. Keys are written as gpui and Zed write them: {}; see {DOCS}.", keys::SUPPORTED));
                continue;
            }
            match target {
                serde_json::Value::Null => section.bindings.push((key.clone(), None)),
                serde_json::Value::String(id) if registry.get(id).is_some_and(|a| a.display_only()) => out.errors.push(format!(
                    "{at}: “{id}” for “{key}” is a key its view reads itself (the Artboard's keys are remapped in its own shortcut editor, the Drawing's tool letters are fixed); keymap.json binds the app's ids ({DOCS})."
                )),
                serde_json::Value::String(id) if registry.get(id).is_some() => section.bindings.push((key.clone(), Some(id.clone()))),
                serde_json::Value::String(id) => out.errors.push(unknown_action(&at, key, id, registry)),
                serde_json::Value::Array(_) => out.errors.push(format!("{at}: “{key}” names an action with arguments; this app's actions take none, so write its id alone (\"pane::SplitRight\"); see {DOCS}.")),
                _ => out.errors.push(format!("{at}: “{key}” must map to an action id or null; see {DOCS}.")),
            }
        }
        out.sections.push(section);
    }
    out
}

/// The error for an id the registry doesn't have, with the nearest ids.
fn unknown_action(at: &str, key: &str, id: &str, registry: &Registry) -> String {
    let suggestions = nearest(id, registry);
    let hint = if suggestions.is_empty() { String::new() } else { format!(" Did you mean {}?", suggestions.join(", ")) };
    format!(
        "{at}: unknown action “{id}” for “{key}”.{hint} Actions are this app's ids, such as pane::SplitRight and palette::Commands; every one is listed in Settings → Hotkeys and {DOCS}."
    )
}

/// Up to three ids closest to `id`: the same name after `::`, else the
/// fewest edits.
fn nearest(id: &str, registry: &Registry) -> Vec<&'static str> {
    let name = id.rsplit("::").next().unwrap_or(id).to_lowercase();
    let mut same: Vec<&'static str> = registry.ids().filter(|i| i.rsplit("::").next().is_some_and(|n| n.to_lowercase() == name)).collect();
    if same.is_empty() {
        let mut scored: Vec<(usize, &'static str)> = registry.ids().map(|i| (distance(&i.to_lowercase(), &id.to_lowercase()), i)).collect();
        scored.sort();
        same = scored.into_iter().take_while(|(d, _)| *d <= 4).map(|(_, i)| i).collect();
    }
    same.truncate(3);
    same
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = (row[j + 1] + 1).min(row[j] + 1).min(previous + usize::from(ca != *cb));
            previous = here;
        }
    }
    row[b.len()]
}

/// `text` without `//` and `/* */` comments outside strings (Zed's
/// keymap.json allows them).
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                out.push(c);
            }
            ('/', Some('/')) => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            _ => out.push(c),
        }
    }
    out
}
