//! Restart agent session (T3 Code's "Restart session", features audit P2
//! 33): ends the chat's session so the next message starts a new one,
//! picking up MCP servers added or changed since (`Command::RestartSession`).
//! From the command palette (`chat::RestartSession`) and the details card.

use super::*;

actions!(chat_pane, [RestartSession, ShowUsage]);

impl ChatPane {
    /// The Usage page (`usage_page`): a chat opened from it opens here.
    pub fn open_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.entity().downgrade();
        let opener: std::rc::Rc<dyn Fn(String, &mut Window, &mut App)> = std::rc::Rc::new(move |id, _, cx| {
            let _ = pane.update(cx, |pane, cx| pane.open_related(&id, cx));
        });
        crate::chat::usage_page::open(Some(self.hub.clone()), opener, window, cx);
    }

    pub fn restart_session(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::RestartSession { thread }, cx));
        self.error = update.errors.last().cloned();
        cx.notify();
    }

    /// The details card's Session section: Restart, while the chat isn't replying.
    pub(super) fn session_section(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let thread = self.thread.as_ref()?;
        let state = self.hub.read(cx).service.engine().thread(thread)?;
        // An agent's chat runs in its parent's session.
        if state.record.meta.subagent_of.is_some() || state.record.messages.is_empty() {
            return None;
        }
        let busy = state.record.meta.status.busy();
        let agent = state.record.provider().name();
        let button = ::ui::Button::new("chat-details-restart-session")
            .icon("rotate-ccw")
            .label("Restart session")
            .ghost()
            .small()
            .disabled(busy)
            .tooltip(if busy {
                format!("{agent} is replying. Stop it first.")
            } else {
                format!("Start {agent} again, with your MCP servers as they are now")
            })
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.restart_session(cx)));
        Some(
            div()
                .px(px(8.))
                .pt(px(8.))
                .pb(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_h(px(32.))
                        .px(px(6.))
                        .mb(px(4.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.muted_foreground)
                        .child("Session"),
                )
                .child(div().px(px(2.)).child(div().relative().child(button).child(super::probe::probe("chat-details-restart-session"))))
                .into_any_element(),
        )
    }
}
