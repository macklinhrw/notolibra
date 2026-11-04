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

/// `"⇧⌘P"` → `["⇧⌘P"]`, `"Esc"` → `["Esc"]`, `"⌘ Enter"` → `["⌘",
/// "Enter"]`: one cap per word, modifiers joined to their key as macOS
/// menus and T3 Code write them (November 4, 2026; separate ⌘ and K caps
/// 2 px apart read as one smudge at 1x).
pub fn caps(keys: &str) -> Vec<String> {
    keys.split_whitespace().map(str::to_owned).collect()
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = crate::colors(cx);
        // T3 Code's kbd: 20 px, square at least, a faint text-colour fill,
        // no edge, medium muted text.
        div().flex().flex_none().items_center().gap(px(4.)).children(caps(&self.keys).into_iter().map(|cap| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(20.))
                .h(px(20.))
                .px(px(5.))
                .rounded(radius::SM)
                .bg(c.foreground.opacity(crate::tint::alpha(c, 0.07, 0.1)))
                .font_family(FONT)
                .text_style(Type::Small)
                .font_weight(crate::tokens::CONTROL_WEIGHT)
                // A step above muted, so the key reads on its fill in low
                // contrast themes (Gruvbox's muted on the cap was 3.7:1).
                .text_color(crate::mix(c.muted_foreground, c.foreground, 0.35))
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
    fn one_cap_per_word() {
        assert_eq!(caps("⇧⌘P"), ["⇧⌘P"]);
        assert_eq!(caps("Esc"), ["Esc"]);
        assert_eq!(caps("⌘ Enter"), ["⌘", "Enter"]);
        assert!(caps("  ").is_empty());
    }
}
