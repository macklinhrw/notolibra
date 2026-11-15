//! Real key presses and typing for the agents: `press_key` sends a key
//! with its modifiers as the engine's own key events (`Page::send_key`,
//! through `BrowserPane::press_keystroke`), so the page sees trusted events
//! (`event.isTrusted`) exactly as from the keyboard, repeated presses a
//! person's gap apart (`human`); `type_on_page` uses the same for `submit`
//! (a real Enter), and types its text key by key (`human::type_text`,
//! `BrowserPane::type_character`).

use super::frames::{Ref, ref_of};
use super::*;

/// gpui's key for a key as an agent names it (DOM `key` names, gpui's,
/// or a character), with the modifiers given.
pub(super) fn keystroke(key: &str, modifiers: &[String]) -> Result<Keystroke, String> {
    let mut parts: Vec<String> = modifiers.iter().map(|m| m.trim().to_lowercase()).filter(|m| !m.is_empty()).collect();
    // "cmd+a", "Control+Enter": the modifiers in the key.
    let key = match key.rsplit_once('+').filter(|(mods, last)| !mods.is_empty() && !last.is_empty()) {
        Some((mods, last)) => {
            parts.extend(mods.split('+').map(|m| m.trim().to_lowercase()));
            last.to_owned()
        }
        None => key.to_owned(),
    };
    let mut held = Modifiers::default();
    for part in &parts {
        match part.as_str() {
            "cmd" | "command" | "meta" | "super" | "platform" | "⌘" => held.platform = true,
            "ctrl" | "control" | "⌃" => held.control = true,
            "alt" | "option" | "opt" | "⌥" => held.alt = true,
            "shift" | "⇧" => held.shift = true,
            other => return Err(format!("“{other}” isn't a modifier; they are cmd, ctrl, alt and shift.")),
        }
    }
    let lower = key.to_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => Some("enter"),
        "escape" | "esc" => Some("escape"),
        "tab" => Some("tab"),
        "space" | "spacebar" => Some("space"),
        "backspace" => Some("backspace"),
        "delete" | "del" => Some("delete"),
        "arrowup" | "up" => Some("up"),
        "arrowdown" | "down" => Some("down"),
        "arrowleft" | "left" => Some("left"),
        "arrowright" | "right" => Some("right"),
        "pageup" => Some("pageup"),
        "pagedown" => Some("pagedown"),
        "home" => Some("home"),
        "end" => Some("end"),
        _ => None,
    };
    if let Some(named) = named {
        let key_char = match named {
            "space" => Some(" ".to_owned()),
            _ => None,
        };
        return Ok(Keystroke { modifiers: held, key: named.into(), key_char });
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => {
            if c.is_uppercase() {
                held.shift = true;
            }
            let base = c.to_lowercase().to_string();
            let typed = if held.platform || held.control {
                None
            } else if held.shift {
                Some(c.to_uppercase().to_string())
            } else {
                Some(c.to_string())
            };
            Ok(Keystroke { modifiers: held, key: base, key_char: typed })
        }
        _ => Err(format!(
            "“{key}” isn't a key press_key knows: Enter, Escape, Tab, Space, Backspace, Delete, ArrowUp/Down/Left/Right, PageUp, PageDown, Home, End, or one character."
        )),
    }
}

/// The key as the answer names it: ⌘⇧A, Enter.
fn key_label(keystroke: &Keystroke) -> String {
    let m = &keystroke.modifiers;
    let mut out = String::new();
    for (on, mark) in [(m.control, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.platform, "⌘")] {
        if on {
            out.push_str(mark);
        }
    }
    let key = match keystroke.key.as_str() {
        "enter" => "Enter".to_owned(),
        "escape" => "Escape".to_owned(),
        "tab" => "Tab".to_owned(),
        "space" => "Space".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" => "Delete".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "pageup" => "Page Up".to_owned(),
        "pagedown" => "Page Down".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        other => other.to_uppercase(),
    };
    out.push_str(&key);
    out
}

/// Focuses the element `ARGS.ref` (in view first): what it is.
pub(super) const FOCUS: &str = r#"
const el = byRef(ARGS.ref);
if (!el) return { missing: true };
el.scrollIntoView({ block: 'center', behavior: 'instant' });
if (el.focus) el.focus({ preventScroll: true });
if (ARGS.select) {
  if ((el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') && el.select) { if (ARGS.append) { const n = el.value.length; el.setSelectionRange(n, n); } else el.select(); }
  else if (el.isContentEditable) { const range = document.createRange(); range.selectNodeContents(el); if (ARGS.append) range.collapse(false); const s = getSelection(); s.removeAllRanges(); s.addRange(range); }
}
return { what: kind(el) + (label(el) ? ' “' + label(el) + '”' : ''), disabled: !!el.disabled || !!el.readOnly };
"#;

/// The element `ARGS.ref`, and its value (as `type_on_page` reports it).
pub(super) const VALUE: &str = r#"
const el = byRef(ARGS.ref);
if (!el) return { missing: true };
const what = kind(el) + (label(el) ? ' “' + label(el) + '”' : '');
const value = el.type === 'password' ? '••••' : typeof el.value === 'string' ? clean(el.value, 200) : clean(el.innerText, 200);
return { what, value };
"#;

/// The element with focus, and its value.
pub(super) const FOCUSED: &str = r#"
let el = document.activeElement;
while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
const d = { ...page(), what: '' };
if (!el || el === document.body || el === document.documentElement) return d;
d.what = kind(el) + (label(el) ? ' “' + label(el) + '”' : '');
if (el.tagName === 'INPUT' && el.type === 'password') d.value = el.value ? '••••' : '';
else if (typeof el.value === 'string') d.value = clean(el.value, 200);
else if (el.isContentEditable) d.value = clean(el.innerText, 200);
return d;
"#;

/// Focuses `reference`'s element in its frame: what it is.
pub(super) async fn focus(tab: &WebTab, reference: &Ref, select: Option<bool>, cx: &mut AsyncApp) -> Result<String, String> {
    let args = json!({ "ref": reference.n, "select": select.is_some(), "append": select == Some(true) });
    let asked = cx.update(|cx| evaluate_json_in(&tab.pane, reference.frame.as_deref(), page_script(FOCUS, &args), cx));
    let answer = asked.await?;
    if answer["missing"] == true {
        let now = cx.update(|cx| shown(&tab.pane, cx));
        return Err(missing(reference, &tab.id, &now));
    }
    if answer["disabled"] == true {
        return Err(format!("[{reference}] {} is disabled or read-only.", answer["what"].as_str().unwrap_or("element")));
    }
    Ok(answer["what"].as_str().unwrap_or("element").to_owned())
}

/// What has focus in `frame` now, in words: “ Focus: textbox “Search” = “rust”.”
pub(super) async fn focused(tab: &WebTab, frame: Option<&str>, cx: &mut AsyncApp) -> String {
    let asked = cx.update(|cx| evaluate_json_in(&tab.pane, frame, page_script(FOCUSED, &json!({})), cx));
    match asked.await {
        Ok(answer) => match answer["what"].as_str().filter(|w| !w.is_empty()) {
            Some(what) => format!(" Focus: {what}{}.", answer["value"].as_str().map(|v| format!(" = “{v}”")).unwrap_or_default()),
            None => " Nothing on the page has focus.".into(),
        },
        Err(_) => String::new(),
    }
}

fn press_key(call: Call, cx: &mut App) -> Task<ToolResult> {
    let tab = match acting_tab(&call, cx) {
        Ok(tab) => tab,
        Err(error) => return super::super::ready(Err(error)),
    };
    let Some(key) = call.args.text("key") else {
        return super::super::ready(Err("Give `key`: Enter, Escape, Tab, ArrowDown, a letter…".into()));
    };
    let modifiers: Vec<String> = match call.args.get("modifiers") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Some(Value::String(text)) => text.split([',', '+', ' ']).map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    let keystroke = match keystroke(&key, &modifiers) {
        Ok(keystroke) => keystroke,
        Err(error) => return super::super::ready(Err(error)),
    };
    let reference = match ref_of(&call) {
        Ok(reference) => reference,
        Err(error) => return super::super::ready(Err(error)),
    };
    let times = match call.args.int("times", 1) {
        Ok(times) => times.unwrap_or(1).min(50) as usize,
        Err(error) => return super::super::ready(Err(error)),
    };
    if tab.pane.read(cx).page().is_none() {
        return super::super::ready(Err(format!("Tab [{}] has no page yet.", tab.id)));
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let on = match &reference {
            Some(reference) => match focus(&tab, reference, None, cx).await {
                Ok(what) => format!(" on [{reference}] {what}"),
                Err(error) => return ToolResult::failed(error),
            },
            None => String::new(),
        };
        let before = cx.update(|cx| shown(&tab.pane, cx));
        let tabs_before = cx.update(|cx| web_tab_ids(&call, cx));
        // Enter may submit a form: at a person's pace after the last load.
        if keystroke.key == "enter" {
            super::human::before_load(call.chat.as_deref(), &before.url, cx).await;
        }
        let mut sent = true;
        for i in 0..times {
            if i > 0 {
                super::human::pause(super::human::timing().key_gap, cx).await;
            }
            sent &= cx.update(|cx| tab.pane.read(cx).press_keystroke(&keystroke));
        }
        if !sent {
            return ToolResult::failed(format!("{} couldn't be sent to the page.", key_label(&keystroke)));
        }
        super::human::pause(super::human::timing().after, cx).await;
        let after = aftermath(&call, &tab, &before, &tabs_before, cx).await;
        let focus = if cx.update(|cx| tab.pane.read(cx).pending_dialog()).is_some() {
            String::new()
        } else {
            focused(&tab, reference.as_ref().and_then(|r| r.frame.as_deref()), cx).await
        };
        let waited = super::wait::after(&call, &tab, cx).await;
        let count = if times > 1 { format!(" {times} times") } else { String::new() };
        ToolResult::ok(format!("Pressed {}{count}{on} (real key presses).{focus} {after}{waited}", key_label(&keystroke)))
    })
}

pub(super) fn tool() -> Tool {
    Tool {
        name: "press_key",
        category: Category::Web,
        effect: Effect::Changes,
        description: "Press a key on a web tab as the keyboard would (real key events the page trusts): Enter, Escape, Tab, Space, Backspace, Delete, ArrowUp/Down/Left/Right, PageUp, PageDown, Home, End or one character, with `modifiers` (cmd, ctrl, alt, shift; ⌘C, ⌘V and the like are the page's copy, paste…). It goes to the element with focus, or to `ref`'s element (from page_elements), focused first. Use it to close a menu or modal (Escape), confirm (Enter), move through lists (arrows) or use a site's shortcuts. Then says whether the tab navigated and what has focus. It acts on the website as the user: never press keys that send, buy or delete unless the user asked.",
        schema: || {
            (
                json!({
                    "tab": tab_arg(),
                    "key": string("The key: Enter, Escape, Tab, Space, Backspace, Delete, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp, PageDown, Home, End, or one character (\"a\", \"/\")."),
                    "modifiers": { "type": "array", "items": { "type": "string", "enum": ["cmd", "ctrl", "alt", "shift"] }, "description": "Keys held while pressing it." },
                    "ref": super::frames::ref_schema("The element to focus first"),
                    "times": integer("Press it this many times (default 1, at most 50).", 1),
                    "wait_for": super::wait::wait_for_arg()
                }),
                &["key"],
            )
        },
        title: |args, now| {
            let modifiers: Vec<String> = args
                .get("modifiers")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default();
            let key = keystroke(&args.show("key"), &modifiers).map(|k| key_label(&k)).unwrap_or_else(|_| args.show("key"));
            format!("{} {key}", if now { "Pressing" } else { "Pressed" })
        },
        run: press_key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn keys_read_as_the_page_expects() {
        let enter = keystroke("Enter", &[]).unwrap();
        assert_eq!((enter.key.as_str(), enter.modifiers), ("enter", Modifiers::default()));
        let select_all = keystroke("cmd+a", &[]).unwrap();
        assert!(select_all.modifiers.platform && select_all.key == "a" && select_all.key_char.is_none());
        let capital = keystroke("A", &[]).unwrap();
        assert!(capital.modifiers.shift && capital.key == "a" && capital.key_char.as_deref() == Some("A"));
        let shifted = keystroke("ArrowDown", &["shift".into()]).unwrap();
        assert_eq!(key_label(&shifted), "⇧↓");
        assert!(keystroke("F13", &[]).is_err() && keystroke("x", &["hyper".into()]).is_err());
    }
}
