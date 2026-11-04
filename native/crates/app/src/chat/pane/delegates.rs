//! The pane's part in chats agents start and scheduled runs
//! (docs/native-chat.md, October 28, 2026; `app_tools::chats`,
//! `chat::schedules_dialog`):
//!
//! - **An agent asking to message a chat it didn't start** (`send_to_chat`):
//!   a warning banner on the composer, as tab requests are, with the chat's
//!   title, the message and Allow / Deny.
//! - **The Schedules dialog** opens from the chat list's header, offering
//!   the chat shown as a run's target.
//! - **The details card** (`agents.rs`): a chat an agent started names the
//!   chat that started it (Lineage, "Started by"); a chat's own schedules
//!   follow (T3's Automations). The chats a chat started are among its
//!   agents (D13), with their own provider's mark.

use super::*;
use crate::chat::chat_tools::ChatAsks;

impl ChatPane {
    /// The first message this chat's agent asks to send to another chat.
    pub(super) fn render_chat_ask(&self, agent: &str, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let thread = self.thread.as_ref()?;
        let (id, target, message) = ChatAsks::of(thread, cx)?;
        let asks = ChatAsks::entity(cx);
        let allow = asks.clone();
        let actions = div()
            .flex()
            .w_full()
            .justify_end()
            .gap(px(6.))
            .pt(px(4.))
            .child(div().relative().child(::ui::Button::new(SharedString::from(format!("chat-ask-{id}-deny"))).label("Deny").xsmall().outline().on_click(move |_: &ClickEvent, _, cx| asks.update(cx, |a, cx| a.answer(id, false, cx)))).child(super::probe::probe("chat-ask-deny")))
            .child(div().relative().child(::ui::Button::new(SharedString::from(format!("chat-ask-{id}-allow"))).label("Allow").xsmall().primary().on_click(move |_: &ClickEvent, _, cx| allow.update(cx, |a, cx| a.answer(id, true, cx)))).child(super::probe::probe("chat-ask-allow")));
        let content = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(2.))
            .w_full()
            .min_w_0()
            .child(div().text_style(::ui::Type::Caption).font_weight(FontWeight::MEDIUM).text_color(pal.warning).child(format!("{agent} wants to message another chat")))
            .child(div().w_full().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(pal.document_foreground).child(format!("‘{target}’")))
            .child(div().w_full().text_color(pal.muted_foreground).child(message))
            .child(actions);
        Some(::ui::Banner::new(SharedString::from(format!("chat-ask-{id}"))).tone(::ui::Tone::Warning).spacious().icon(::ui::Icon::new("messages-square").size_px(px(16.)).color(pal.warning)).content(content))
    }

    /// The Schedules dialog, the shown chat (once it has messages) offered as a target.
    pub fn open_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.record(cx).filter(|r| !r.messages.is_empty() && r.meta.subagent_of.is_none()).map(|r| (r.meta.id.clone(), r.meta.title.clone()));
        let pane = cx.entity().downgrade();
        let opener: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |id, _, cx| {
            let _ = pane.update(cx, |pane, cx| pane.open_related(&id, cx));
        });
        crate::chat::schedules_dialog::open(self.hub.clone(), chat, opener, window, cx);
    }

    /// The chat's own schedules for the details card.
    pub(super) fn schedules_section(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let thread = self.thread.clone()?;
        crate::chat::schedules_dialog::details_section(&self.hub, &thread, pal, cx)
    }
}
