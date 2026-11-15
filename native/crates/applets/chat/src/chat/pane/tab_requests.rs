//! A chat's request to act in one of the user's web tabs or terminals (`request_tab`,
//! `app_tools::tab_control`), in a warning banner on the composer as the
//! approvals are: the tab, the agent's reason, Allow and Deny; or a step
//! handed to the user (`hand_over_tab`): the tab, what to do, Done and Skip.
//! The tab itself shows the same request under its toolbar.

use super::*;
use crate::chat::tab_control::{RequestKind, TabControl};

impl ChatPane {
    /// The first tab request this chat has waiting, as a banner.
    pub(super) fn render_tab_request(&self, agent: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let thread = self.thread.as_ref()?;
        let requests = TabControl::requests_of(thread, cx);
        let request = requests.first()?.clone();
        let id = request.id;
        let control = TabControl::entity(cx);
        let allow = control.clone();
        let hand_over = request.kind == RequestKind::HandOver;
        let (no, yes) = if hand_over { ("Skip", "Done") } else { ("Deny", "Allow") };
        // The buttons go under the text, so a narrow chat still shows the
        // tab and the reason whole.
        let actions = div()
            .flex()
            .w_full()
            .justify_end()
            .gap(px(6.))
            .pt(px(4.))
            .child(
                ::ui::Button::new(SharedString::from(format!("tab-request-{id}-deny")))
                    .label(no)
                    .xsmall()
                    .outline()
                    .on_click(move |_: &ClickEvent, _, cx| control.update(cx, |c, cx| c.answer(id, false, cx))),
            )
            .child(
                ::ui::Button::new(SharedString::from(format!("tab-request-{id}-allow")))
                    .label(yes)
                    .xsmall()
                    .primary()
                    .on_click(move |_: &ClickEvent, _, cx| allow.update(cx, |c, cx| c.answer(id, true, cx))),
            );
        let content = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(2.))
            .w_full()
            .min_w_0()
            .child(div().text_style(::ui::Type::Caption).font_weight(FontWeight::MEDIUM).text_color(pal.warning).child(
                match (hand_over, request.terminal) {
                    (true, true) => format!("{agent} needs you in a terminal"),
                    (true, false) => format!("{agent} needs you in a tab"),
                    (false, true) => format!("{agent} wants to use your terminal"),
                    (false, false) => format!("{agent} wants to use your tab"),
                },
            ))
            .child(
                div()
                    .flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(6.))
                    .text_color(pal.document_foreground)
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(format!("‘{}’", request.title)))
                    .child(div().flex_none().text_color(pal.muted_foreground).child(request.site.clone())),
            )
            .child(div().w_full().text_color(pal.muted_foreground).child(request.reason.clone()))
            .child(actions);
        Some(
            ::ui::Banner::new(SharedString::from(format!("tab-request-{id}")))
                .tone(::ui::Tone::Warning)
                .spacious()
                .icon(
                    ::ui::Icon::new(if hand_over {
                        "hand"
                    } else if request.terminal {
                        "square-terminal"
                    } else {
                        "globe"
                    })
                    .size_px(px(16.))
                    .color(pal.warning),
                )
                .content(content),
        )
    }
}
