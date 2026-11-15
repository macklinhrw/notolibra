//! A reply cut off by the app closing (`ThreadRecord::closed_mid_reply`):
//! a banner on the composer says so, with Continue, which sends what picks
//! it up (`super::super::resume_text`: "Continue where you left off.", or a
//! lesson's resume event). A lesson's agents also resume by themselves
//! (`learn::agents::resume_closed`).

use super::*;

impl ChatPane {
    fn closed_thread(&self, cx: &App) -> Option<String> {
        let thread = self.thread.clone()?;
        self.hub.read(cx).service.engine().thread(&thread).is_some_and(|t| t.record.closed_mid_reply()).then_some(thread)
    }

    pub fn closed_banner_for_test(&self, cx: &App) -> bool {
        self.closed_thread(cx).is_some()
    }

    /// Picks the cut-off reply up again.
    pub fn continue_closed(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.closed_thread(cx) else { return };
        let text = super::super::resume_text(self.hub.read(cx).space);
        // `resume:` marks it the app's (`chat_model::origin`), not yours.
        let client_id = format!("resume:{thread}:{}", uuid::Uuid::new_v4());
        let command = Command::Send { thread, client_id, text, context: Vec::new(), workspace: None };
        let update = self.hub.update(cx, |hub, cx| hub.command(command, cx));
        self.error = update.errors.last().cloned();
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    pub(super) fn render_closed_banner(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        self.closed_thread(cx)?;
        let content = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .min_w_0()
            .child(div().font_weight(FontWeight::MEDIUM).text_color(pal.foreground).child("Cut off when Notolibra closed"))
            .child(
                div()
                    .text_style(::ui::Type::Caption)
                    .text_color(pal.muted_foreground)
                    .child("The last reply stopped partway. Continue picks it up where it left off."),
            );
        Some(
            ::ui::Banner::new("chat-closed")
                .tone(::ui::Tone::Warning)
                .icon(::ui::Icon::new("rotate-ccw").size_px(px(13.)).color(pal.warning))
                .content(content)
                .action(
                    ::ui::Button::new("chat-closed-continue")
                        .label("Continue")
                        .primary()
                        .xsmall()
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.continue_closed(cx))),
                ),
        )
    }
}
