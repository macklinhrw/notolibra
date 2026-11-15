//! The strip under a web tab's toolbar, or over a terminal, that says which
//! chat may act in it (`app_tools::tab_control`): a chat asking for the tab
//! (Allow, Deny), a chat the user let in (Take back), or the chat that
//! opened it (Take over; with a terminal, why: `open_terminal`'s
//! `because`). Nothing shows on the user's own tabs.

use crate::app_tools::tab_control::{RequestKind, TabControl};
use ::ui::StyledExt as _;

use gpui_kit::*;

/// The strip, when a chat is asking for the tab or acting in it; `because`
/// is why the chat opened it, when it says; `terminal` names it a terminal.
/// Registered as the host's agent strip (`crate::host::agent_strip`) at startup.
pub fn strip(pane: EntityId, because: Option<String>, terminal: bool, cx: &mut App) -> Option<AnyElement> {
    let control = TabControl::of(pane, cx);
    let request = TabControl::request_on(pane, cx);
    if request.is_none() && control.agent().is_none() {
        return None;
    }
    let c = *::ui::colors(cx);
    let vault = crate::appearance::vault(cx).map(|v| v.to_owned());
    let entity = TabControl::entity(cx);
    let name = |chat: &str| crate::app_tools::tab_control::chat_title(vault.as_deref(), chat, cx);
    let button = |id: &str, label: &'static str| ::ui::Button::new(SharedString::from(format!("agent-control-{id}"))).label(label).xsmall();
    // (tone, icon, the chat, what it does, the request's reason, buttons)
    let (tone, icon, who, says, why, actions): (Hsla, &str, String, &str, Option<String>, Vec<AnyElement>) = if let Some(request) = request
    {
        let (deny, allow, id) = (entity.clone(), entity.clone(), request.id);
        let hand_over = request.kind == RequestKind::HandOver;
        let (no, yes) = if hand_over { ("Skip", "Done") } else { ("Deny", "Allow") };
        (
            c.warning,
            if hand_over {
                "hand"
            } else if request.terminal {
                "square-terminal"
            } else {
                "globe"
            },
            request.chat_title.clone(),
            match (hand_over, terminal) {
                (true, _) => "needs you here",
                (false, true) => "wants to use this terminal",
                (false, false) => "wants to use this tab",
            },
            Some(format!("— {}", request.reason)),
            vec![
                button("deny", no)
                    .outline()
                    .on_click(move |_: &ClickEvent, _, cx| deny.update(cx, |c, cx| c.answer(id, false, cx)))
                    .into_any_element(),
                button("allow", yes)
                    .primary()
                    .on_click(move |_: &ClickEvent, _, cx| allow.update(cx, |c, cx| c.answer(id, true, cx)))
                    .into_any_element(),
            ],
        )
    } else if let Some(owner) = &control.owner {
        (
            c.muted_foreground,
            "bot",
            name(owner),
            if terminal { "opened this terminal" } else { "opened this tab" },
            because.map(|why| format!("— {why}")),
            vec![
                button("take-over", "Take over")
                    .ghost()
                    .tooltip("The chat can act in a tab it opened. Take over to make it yours")
                    .on_click(move |_: &ClickEvent, _, cx| entity.update(cx, |c, cx| c.take_over(pane, cx)))
                    .into_any_element(),
            ],
        )
    } else {
        let granted = control.granted.clone().unwrap_or_default();
        (
            c.accent,
            "bot",
            name(&granted),
            if terminal { "is using this terminal" } else { "is using this tab" },
            None,
            vec![
                button("take-back", "Take back")
                    .outline()
                    .tooltip("Stop the chat acting in this tab")
                    .on_click(move |_: &ClickEvent, _, cx| entity.update(cx, |c, cx| c.take_back(pane, cx)))
                    .into_any_element(),
            ],
        )
    };
    let tinted = tone != c.muted_foreground;
    Some(
        div()
            .flex()
            .flex_row()
            .items_center()
            .id("agent-control")
            .flex_none()
            .w_full()
            .min_w_0()
            .gap(px(8.))
            .px(px(10.))
            .py(px(4.))
            .border_b_1()
            .border_color(if tinted { tone.opacity(0.28) } else { c.border })
            .bg(if tinted { ::ui::mix(c.surface, tone, 0.08) } else { c.surface })
            .text_style(::ui::Type::Small)
            .child(::ui::Icon::new(icon).size_px(px(14.)).color(tone))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(px(4.))
                    .whitespace_nowrap()
                    // The reason gives way first, then the chat's name and what it does.
                    .child(
                        div()
                            .min_w(px(48.))
                            .max_w(px(180.))
                            .overflow_hidden()
                            .text_ellipsis()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.foreground)
                            .child(who),
                    )
                    .child(div().min_w(px(40.)).overflow_hidden().text_ellipsis().text_color(c.muted_foreground).child(says))
                    .children(
                        why.map(|why| div().flex_1().min_w_0().overflow_hidden().text_ellipsis().text_color(c.muted_foreground).child(why)),
                    ),
            )
            .child(div().flex().flex_row().items_center().flex_none().gap(px(6.)).children(actions))
            .into_any_element(),
    )
}
