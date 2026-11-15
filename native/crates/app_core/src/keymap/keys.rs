//! Key strings in gpui's (and Zed's) form, `cmd-shift-k` or a sequence
//! `ctrl-w h`: checking one, and showing it as macOS writes it (`⇧⌘K`,
//! `⌃W H`).

/// The modifiers a key may carry, in gpui's names. `secondary` is Zed's
/// platform-neutral name for ⌘ on macOS.
pub const MODIFIERS: &[&str] = &["cmd", "ctrl", "alt", "shift", "fn", "secondary"];

/// Named keys besides letters, digits and punctuation.
pub const NAMED: &[&str] = &[
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "insert",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
    "f13",
    "f14",
    "f15",
    "f16",
    "f17",
    "f18",
    "f19",
    "f20",
];

/// Punctuation keys, as they arrive (shifted symbols arrive as themselves:
/// ⇧⌘\ is `cmd-|`, ⇧⌘[ is `cmd-{`).
const PUNCTUATION: &str = "`~!@#$%^&*()-_=+[]{}\\|;:'\",.<>/?";

/// What [`check`] accepts, for error messages.
pub const SUPPORTED: &str = "modifiers cmd, ctrl, alt, shift and fn joined to a key with `-` (`cmd-shift-k`); keys a–z, 0–9, punctuation, and enter, escape, tab, space, backspace, delete, insert, up, down, left, right, home, end, pageup, pagedown, f1–f20; a sequence is keystrokes separated by spaces (`ctrl-w h`)";

/// Checks one key string; the error names the part it doesn't know.
pub fn check(keys: &str) -> Result<(), String> {
    let strokes: Vec<&str> = keys.split_whitespace().collect();
    if strokes.is_empty() {
        return Err("an empty key".into());
    }
    for stroke in strokes {
        let (mods, key) = split(stroke);
        for m in &mods {
            if !MODIFIERS.contains(m) {
                return Err(format!("unknown modifier “{m}” in “{stroke}”"));
            }
        }
        let known = key.chars().count() == 1 && (key.chars().all(|c| c.is_ascii_alphanumeric()) || PUNCTUATION.contains(key))
            || NAMED.contains(&key);
        if !known {
            return Err(format!("unknown key “{key}” in “{stroke}”"));
        }
    }
    Ok(())
}

/// A keystroke's modifiers and key: `cmd--` is ⌘ and `-`, `cmd-shift-k` is
/// ⌘⇧ and `k`.
fn split(stroke: &str) -> (Vec<&str>, &str) {
    let mut mods = Vec::new();
    let mut rest = stroke;
    while let Some(at) = rest.find('-') {
        if at == 0 || at + 1 == rest.len() {
            break;
        }
        mods.push(&rest[..at]);
        rest = &rest[at + 1..];
    }
    (mods, rest)
}

/// The same keys in one spelling, so two strings for one key compare equal
/// (`alt-cmd-t` and `cmd-alt-t`).
pub fn normalize(keys: &str) -> String {
    keys.split_whitespace()
        .map(|stroke| {
            let (mut mods, key) = split(stroke);
            mods.iter_mut().for_each(|m| {
                if *m == "secondary" {
                    *m = "cmd";
                }
            });
            mods.sort_by_key(|m| MODIFIERS.iter().position(|x| x == m).unwrap_or(9));
            mods.dedup();
            let mut out = mods.join("-");
            if !out.is_empty() {
                out.push('-');
            }
            out.push_str(&key.to_lowercase());
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `cmd-shift-k` → `⇧⌘K`, `ctrl-w h` → `⌃W H`, `cmd-|` → `⇧⌘\` (macOS's
/// order: ⌃ ⌥ ⇧ ⌘, then the key).
pub fn label(keys: &str) -> String {
    keys.split_whitespace().map(stroke_label).collect::<Vec<_>>().join(" ")
}

fn stroke_label(stroke: &str) -> String {
    let (mods, key) = split(stroke);
    let has = |m: &str| mods.contains(&m) || (m == "cmd" && mods.contains(&"secondary"));
    // A shifted symbol shows as ⇧ and its key, as menus write ⇧⌘\.
    let (key, shifted) = match key {
        "|" => ("\\", true),
        "{" => ("[", true),
        "}" => ("]", true),
        "+" => ("=", true),
        "_" => ("-", true),
        "?" => ("/", true),
        "!" => ("1", true),
        "@" => ("2", true),
        "#" => ("3", true),
        "$" => ("4", true),
        "%" => ("5", true),
        "^" => ("6", true),
        "&" => ("7", true),
        "*" => ("8", true),
        "(" => ("9", true),
        ")" => ("0", true),
        other => (other, false),
    };
    let mut out = String::new();
    if has("fn") {
        out.push_str("fn ");
    }
    if has("ctrl") {
        out.push('⌃');
    }
    if has("alt") {
        out.push('⌥');
    }
    if has("shift") || shifted {
        out.push('⇧');
    }
    if has("cmd") {
        out.push('⌘');
    }
    out.push_str(&match key {
        "enter" => "↵".to_owned(),
        "escape" => "Esc".to_owned(),
        "tab" => "⇥".to_owned(),
        "space" => "Space".to_owned(),
        "backspace" => "⌫".to_owned(),
        "delete" => "⌦".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        "insert" => "Ins".to_owned(),
        k if k.starts_with('f') && k.len() > 1 && k[1..].chars().all(|c| c.is_ascii_digit()) => k.to_uppercase(),
        k => k.to_uppercase(),
    });
    out
}

/// Words a search for `keys` should find: its label and its gpui text
/// (`⇧⌘K cmd-shift-k`).
pub fn search_text(keys: &str) -> String {
    format!("{} {keys}", label(keys))
}

#[cfg(test)]
mod tests {
    use super::{check, label, normalize};

    #[test]
    fn labels_follow_macos_order() {
        assert_eq!(label("cmd-shift-k"), "⇧⌘K");
        assert_eq!(label("alt-cmd-t"), "⌥⌘T");
        assert_eq!(label("ctrl-alt-shift-cmd-["), "⌃⌥⇧⌘[");
        assert_eq!(label("cmd-|"), "⇧⌘\\");
        assert_eq!(label("cmd-{"), "⇧⌘[");
        assert_eq!(label("ctrl-w h"), "⌃W H");
        assert_eq!(label("cmd--"), "⌘-");
        assert_eq!(label("f6"), "F6");
        assert_eq!(label("shift-f6"), "⇧F6");
        assert_eq!(label("escape"), "Esc");
        assert_eq!(label("cmd-alt-left"), "⌥⌘←");
    }

    #[test]
    fn checks_name_what_they_dont_know() {
        assert!(check("cmd-k").is_ok());
        assert!(check("cmd--").is_ok());
        assert!(check("ctrl-w h").is_ok());
        assert!(check("cmd-shift-[").is_ok());
        assert!(check("pagedown").is_ok());
        assert!(check("hyper-k").unwrap_err().contains("hyper"));
        assert!(check("cmd-kk").unwrap_err().contains("kk"));
        assert!(check("command-k").unwrap_err().contains("command"));
        assert!(check("").is_err());
    }

    #[test]
    fn one_key_one_spelling() {
        assert_eq!(normalize("alt-cmd-t"), normalize("cmd-alt-t"));
        assert_eq!(normalize("secondary-k"), "cmd-k");
        assert_eq!(normalize("ctrl-W  h"), "ctrl-w h");
        assert_ne!(normalize("cmd-shift-k"), normalize("cmd-k"));
    }
}
