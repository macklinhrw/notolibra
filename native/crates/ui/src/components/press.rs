//! Triggers toggle what they open (Macklin, October 27, 2026: "if you click
//! a trigger button which opens some sort of menu/dropdown/etc, clicking
//! that trigger again will always close that thing, not re-open it with a
//! flash").
//!
//! A popup closes on a press outside it in the press's capture phase, before
//! the trigger under the pointer hears it, so the trigger found it closed and
//! opened it again. Now a popup closed by a press outside it records the
//! press with its key ([`closed_by_press`]); its trigger, handed that same
//! press, leaves it closed ([`reopens`], [`reopens_click`]). The key names
//! the popup, so a press on another trigger still closes one popup and opens
//! the other. A record is used once.
//!
//! Popups built on gpui-base's popover (`ui::menu::Popover`, `DropdownMenu`)
//! already toggle: their trigger only acts when the open state is what it
//! drew. [`crate::popover_at`] records for its callers.
//!
//! **The one way to close on a press outside** (October 30, 2026: the
//! explainer's reading settings, outline and Learn's lesson list had used
//! gpui's `on_mouse_down_out` directly and reopened again; Macklin: "we need
//! to make sure somehow this *never ever* happens again"):
//! [`PressOutside::close_on_press_outside`] (or [`crate::popover_at`]), and
//! the trigger's click starts with `if ui::press::reopens_click(key, event)
//! { return; }`. A test (`no_popup_reopens_on_its_own_trigger`) reads every
//! crate's source and fails on a bare `on_mouse_down_out`, or a popup key no
//! trigger checks, unless a `press-outside:` comment just above says why
//! (its trigger excluded by bounds; a context menu with no trigger).

use gpui_kit::{App, ClickEvent, InteractiveElement, MouseDownEvent, Pixels, Point, SharedString, Window};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Long enough for a slow click's release; a record is also used up by the
/// first trigger that asks.
const SAME_PRESS: Duration = Duration::from_secs(3);

thread_local! {
    static CLOSED: RefCell<Option<(SharedString, Point<Pixels>, Instant)>> = const { RefCell::new(None) };
}

/// `key`'s popup closed on a press at `position` outside it.
pub fn closed_by_press(key: impl Into<SharedString>, position: Point<Pixels>) {
    CLOSED.with(|closed| *closed.borrow_mut() = Some((key.into(), position, Instant::now())));
}

/// Whether the press at `position` just closed `key`'s popup, so its trigger
/// should leave it closed. Answers yes once.
pub fn reopens(key: &str, position: Point<Pixels>) -> bool {
    CLOSED.with(|closed| {
        let mut closed = closed.borrow_mut();
        let hit = closed.as_ref().is_some_and(|(k, at, when)| {
            k.as_ref() == key
                && (f32::from(at.x - position.x)).abs() < 0.5
                && (f32::from(at.y - position.y)).abs() < 0.5
                && when.elapsed() < SAME_PRESS
        });
        if hit {
            *closed = None;
        }
        hit
    })
}

/// Closing a popup on a press outside it, the standard way.
pub trait PressOutside: InteractiveElement + Sized {
    /// Calls `on_close` on a press outside this element, recording the
    /// press under `key` first, so the trigger the press lands on (which
    /// checks [`reopens_click`] with the same key) leaves the popup closed
    /// instead of opening it again.
    fn close_on_press_outside(
        self,
        key: impl Into<SharedString>,
        on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let key: SharedString = key.into();
        // press-outside: the one sanctioned use; it records the press.
        self.on_mouse_down_out(move |event, window, cx| {
            closed_by_press(key.clone(), event.position);
            on_close(event, window, cx);
        })
    }
}

impl<E: InteractiveElement> PressOutside for E {}

/// [`reopens`] for a click: its press's position (keyboard clicks never are).
pub fn reopens_click(key: &str, event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(click) => reopens(key, click.down.position),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{closed_by_press, reopens};
    use gpui_kit::{point, px};

    /// Every Rust source under `native/crates`, with its path.
    fn sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if path.is_dir() {
                    if name != "target" && !name.starts_with('.') {
                        walk(&path, out);
                    }
                } else if name.ends_with(".rs") {
                    out.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap_or_default()));
                }
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut out = Vec::new();
        walk(&crates, &mut out);
        out
    }

    /// A `press-outside:` comment on the line or within the three above.
    fn excused(lines: &[&str], i: usize) -> bool {
        lines[i.saturating_sub(3)..=i].iter().any(|l| l.contains("press-outside:"))
    }

    /// The first string literal after `at` (up to a `{`): a popup key or its prefix.
    fn key_after(text: &str) -> Option<String> {
        let start = text.find('"')? + 1;
        let end = text[start..].find('"')? + start;
        let key = &text[start..end];
        let key = key.split('{').next().unwrap_or(key);
        (!key.is_empty()).then(|| key.to_owned())
    }

    /// The rule above, for the whole codebase: popups close on a press
    /// outside only through `close_on_press_outside` or `popover_at`, and
    /// each such popup's key is checked by a trigger with `reopens_click`
    /// (or `reopens`), unless a `press-outside:` comment says why not.
    #[test]
    fn no_popup_reopens_on_its_own_trigger() {
        let files = sources();
        let checked: Vec<String> = files
            .iter()
            .flat_map(|(_, text)| {
                let mut keys = Vec::new();
                for pat in ["reopens_click(", "reopens("] {
                    for (at, _) in text.match_indices(pat) {
                        let rest = &text[at + pat.len()..];
                        let call = &rest[..rest.find(')').unwrap_or(rest.len()).min(rest.len())];
                        if let Some(key) = key_after(call) {
                            keys.push(key);
                        }
                    }
                }
                keys
            })
            .collect();
        let mut problems = Vec::new();
        for (path, text) in &files {
            if path.ends_with("press.rs") && path.contains("/ui/") {
                continue;
            }
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if code.contains(".on_mouse_down_out(") && !excused(&lines, i) {
                    problems.push(format!(
                        "{path}:{}: a bare on_mouse_down_out (use close_on_press_outside, and reopens_click in the trigger)",
                        i + 1
                    ));
                }
                for pat in [".close_on_press_outside(", "popover_at(", "popover_anchored("] {
                    if !code.contains(pat) || code.contains("fn ") || excused(&lines, i) {
                        continue;
                    }
                    let after = &code[code.find(pat).unwrap() + pat.len()..];
                    let call = format!("{after} {}", lines.get(i + 1).copied().unwrap_or(""));
                    let first_arg = call.split(',').next().unwrap_or("");
                    match key_after(first_arg) {
                        Some(key) if checked.iter().any(|k| *k == key || k.starts_with(&key) || key.starts_with(k.as_str())) => {}
                        Some(key) => problems.push(format!(
                            "{path}:{}: popup \"{key}\" closes on a press outside, but no trigger checks reopens_click(\"{key}\", ..)",
                            i + 1
                        )),
                        None if path.contains("/ui/src/") => {}
                        None => {
                            problems.push(format!("{path}:{}: give the popup a literal key its trigger checks with reopens_click", i + 1))
                        }
                    }
                }
            }
        }
        assert!(problems.is_empty(), "popups that would reopen on their trigger's second click:\n{}", problems.join("\n"));
    }

    #[test]
    fn the_closing_press_reopens_only_its_own_popup_once() {
        let at = point(px(10.), px(20.));
        closed_by_press("menu", at);
        assert!(!reopens("other", at));
        assert!(!reopens("menu", point(px(12.), px(20.))));
        assert!(reopens("menu", at));
        // Used up: the next press on the trigger opens it.
        assert!(!reopens("menu", at));
    }
}
