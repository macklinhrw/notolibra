//! Keyboard shortcuts as keycaps: `⌘K`, `⇧⌘P`, `Esc`.

use gpui_kit::*;

use crate::styled::StyledExt as _;
use crate::tokens::{FONT, Type, radius};

#[derive(IntoElement)]
pub struct Kbd {
    keys: SharedString,
}

impl Kbd {
    /// `keys` as written (`"⌘K"`); each character of a modifier run and
    /// each word is its own cap.
    pub fn new(keys: impl Into<SharedString>) -> Kbd {
        Kbd { keys: keys.into() }
    }
}

/// `"⇧⌘P"` → `["⇧", "⌘", "P"]`, `"Esc"` → `["Esc"]`, `"⌘ Enter"` →
/// `["⌘", "Enter"]`: modifiers alone, the rest by word.
pub fn caps(keys: &str) -> Vec<String> {
    const MODIFIERS: &str = "⌘⇧⌥⌃";
    let mut caps = Vec::new();
    for word in keys.split_whitespace() {
        let mut rest = word;
        while let Some(c) = rest.chars().next().filter(|c| MODIFIERS.contains(*c)) {
            caps.push(c.to_string());
            rest = &rest[c.len_utf8()..];
        }
        if !rest.is_empty() {
            caps.push(rest.to_owned());
        }
    }
    caps
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        div().flex().flex_none().gap(px(2.)).children(caps(&self.keys).into_iter().map(|cap| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(18.))
                .h(px(18.))
                .px(px(4.))
                .rounded(radius::SM)
                .border_1()
                .border_color(c.border)
                .bg(c.foreground.opacity(0.06))
                .font_family(FONT)
                .text_style(Type::Caption)
                .text_color(c.muted_foreground)
                .child(cap)
        }))
    }
}

/// A palette's or picker's foot: its keys and what they do, on a rule.
pub fn key_hints(hints: &[(&'static str, &'static str)], cx: &App) -> Div {
    let c = crate::colors(cx);
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .px(px(14.))
        .py(px(8.))
        .font_family(FONT)
        .text_style(Type::Caption)
        .text_color(c.muted_foreground)
        .border_t_1()
        .border_color(c.border)
        .children(hints.iter().map(|(keys, what)| div().flex().items_center().gap(px(4.)).child(Kbd::new(*keys)).child(*what)))
}

#[cfg(test)]
mod tests {
    use super::caps;

    #[test]
    fn splits_modifiers_and_words() {
        assert_eq!(caps("⇧⌘P"), ["⇧", "⌘", "P"]);
        assert_eq!(caps("Esc"), ["Esc"]);
        assert_eq!(caps("⌘ Enter"), ["⌘", "Enter"]);
        assert_eq!(caps("⌘⌥←"), ["⌘", "⌥", "←"]);
        assert!(caps("  ").is_empty());
    }
}
