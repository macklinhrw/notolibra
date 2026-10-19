//! A message's own actions (`Timeline.tsx`'s meta rows, `ChatCards.tsx`'s
//! RewindCard; after T3 Code's "Rewind chat to before this message" and
//! "Fork from this response", upstream 5cc99e1, MIT).
//!
//! - **Edit from here** (a user message): asks first, then the chat goes
//!   back to before the message, in the record, the agent's history and the
//!   conversation note; the message comes back to the composer to edit.
//! - **Fork from here** (a user message, and a reply): a new chat with the
//!   conversation through that turn, the agent's history forked with it.
//!
//! A chat the agent can't rewind or fork here (a Claude reply from before
//! anchors were kept) says so in the notice line instead.

use super::{ChatPane, Pal};
use crate::icons;
use chat_model::*;
use chat_model::Role;
use gpui_kit::{prelude::FluentBuilder as _, *};

fn meta_button(id: SharedString, icon: &'static str, hint: &'static str, pal: Pal) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded(px(5.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .hover(move |s| s.bg(pal.hover))
        .child(icons::icon(icon, 13., pal.muted))
        .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(hint).build(window, cx))
}

impl ChatPane {
    /// The meta row's actions: Edit from here (a user message) and Fork from
    /// here (a user message, through its reply; and a finished reply).
    pub(super) fn message_actions(&self, message: &ChatMessage, pal: Pal, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(record) = self.record(cx) else { return Vec::new() };
        let busy = record.meta.status.busy();
        let turn_done = message.turn_id.as_ref().is_some_and(|t| record.turns.iter().any(|turn| &turn.id == t && turn.state != TurnState::Running));
        let mut actions = Vec::new();
        if message.role == Role::User && !busy && message.steer != Some(true) {
            let id = message.id.clone();
            actions.push(
                meta_button(format!("chat-rewind-{}", message.id).into(), "rotate-ccw", "Edit from here: rewind the chat to before this message", pal)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_rewind(&id, cx)))
                    .into_any_element(),
            );
        }
        if turn_done && !message.is_streaming() {
            let id = message.id.clone();
            let hint = if message.role == Role::User { "Fork from here: a new chat with the conversation through this message’s reply" } else { "Fork from here: a new chat with the conversation up to this reply" };
            actions.push(meta_button(format!("chat-fork-{}", message.id).into(), "git-fork", hint, pal).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.fork_from(&id, window, cx))).into_any_element());
        }
        actions
    }

    /// Edit from here: the card asks first.
    pub fn ask_rewind(&mut self, message: &str, cx: &mut Context<Self>) {
        self.rewinding = Some(message.to_owned());
        cx.notify();
    }

    /// Edit from here, confirmed: the message comes back to the composer.
    pub fn rewind_to(&mut self, message: &str, cx: &mut Context<Self>) {
        self.rewinding = None;
        let Some(thread) = self.thread.clone() else { return };
        let Some(sent) = self.record(cx).and_then(|r| r.messages.iter().find(|m| m.id == message).map(|m| (**m).clone())) else { return };
        // Its images are read before the rewind removes the message.
        let images = sent.images.clone().unwrap_or_default();
        let folder = self.hub.read(cx).service.store().images_dir(&thread);
        let stored: Vec<(String, Vec<u8>)> = images.iter().filter_map(|i| Some((i.name.clone(), std::fs::read(folder.join(&i.file)).ok()?))).collect();
        let message = message.to_owned();
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Rewind { thread, message }, cx));
        self.error = update.errors.last().cloned();
        if self.error.is_none() {
            // The message comes back to the composer to edit, with its chips and images.
            self.restore_draft(&sent.text, sent.context.as_deref().unwrap_or(&[]), &[], cx);
            self.add_images(stored, cx);
        }
        cx.notify();
    }

    /// Fork from here: the new chat opens in this pane.
    pub fn fork_from(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let id = uuid::Uuid::new_v4().to_string();
        let (message, fork) = (message.to_owned(), id.clone());
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Fork { thread, message, id: fork }, cx));
        if let Some(error) = update.errors.last() {
            self.error = Some(error.clone());
            cx.notify();
            return;
        }
        self.open_thread(Some(id), cx);
        self.focus(window, cx);
    }

    /// Rewinding asks first: it can't be undone.
    pub(super) fn render_rewind_card(&self, pal: Pal, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.rewinding.clone()?;
        let record = self.record(cx)?;
        let message = record.messages.iter().find(|m| m.id == id)?;
        let agent = record.provider().name();
        let plain = chat_model::context::plain_prompt(&message.text);
        let preview = if plain.chars().count() > 140 { format!("{}…", plain.chars().take(137).collect::<String>()) } else if plain.is_empty() { "Your message".into() } else { plain };
        let button = |key: &'static str, label: &'static str, primary: bool| {
            div()
                .id(key)
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .border_1()
                .text_size(px(12.))
                .cursor_pointer()
                .when(primary, |d| d.bg(pal.accent).border_color(pal.accent).text_color(pal.accent_ink))
                .when(!primary, |d| d.bg(pal.surface).border_color(pal.control_border).text_color(pal.text).hover(move |s| s.bg(pal.hover)))
                .child(label)
        };
        Some(
            div()
                .mb(px(8.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(12.))
                .border_1()
                .border_color(pal.warning_border)
                .bg(pal.warning_surface)
                .text_size(px(13.))
                .child(div().flex().items_center().gap(px(8.)).text_color(pal.text).child(icons::icon("rotate-ccw", 16., pal.warning)).child(div().font_weight(FontWeight::SEMIBOLD).child("Rewind to before this message?")))
                .child(div().mt(px(6.)).text_color(pal.text).child(format!("“{preview}”")))
                .child(div().mt(px(6.)).text_color(pal.muted).child(format!(
                    "It and everything after it leave this chat, its note and {agent}’s memory, and the message comes back to the composer to edit. Files {agent} changed stay as they are."
                )))
                .child(
                    div()
                        .mt(px(10.))
                        .flex()
                        .justify_end()
                        .gap(px(6.))
                        .child(button("chat-rewind-cancel", "Cancel", false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.rewinding = None;
                            cx.notify();
                        })))
                        .child(button("chat-rewind-confirm", "Rewind", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.rewind_to(&id, cx)))),
                )
                .into_any_element(),
        )
    }
}
