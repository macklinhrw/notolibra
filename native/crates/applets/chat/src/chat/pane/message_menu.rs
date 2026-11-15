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

use super::ChatPane;
use ::ui::StyledExt as _;
use chat_model::Role;
use chat_model::*;
use gpui_kit::*;

/// A message's action: a quiet 20 px icon button (T3's `ghost-muted` xs).
fn meta_button(id: SharedString, icon: &'static str, hint: &'static str, _pal: ::ui::Colors) -> ::ui::Button {
    ::ui::Button::new(id).icon(icon).quiet().xsmall().tooltip(hint)
}

impl ChatPane {
    /// The meta row's actions: Edit from here (a user message) and Fork from
    /// here (a user message, through its reply; and a finished reply).
    pub(super) fn message_actions(&self, message: &ChatMessage, pal: ::ui::Colors, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(record) = self.record(cx) else { return Vec::new() };
        let busy = record.meta.status.busy();
        let turn_done =
            message.turn_id.as_ref().is_some_and(|t| record.turns.iter().any(|turn| &turn.id == t && turn.state != TurnState::Running));
        let mut actions = Vec::new();
        if message.role == Role::User && !busy && message.steer != Some(true) {
            let id = message.id.clone();
            actions.push(
                meta_button(
                    format!("chat-rewind-{}", message.id).into(),
                    "pencil",
                    "Edit from here: rewind the chat to before this message",
                    pal,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.ask_rewind(&id, cx)))
                .into_any_element(),
            );
        }
        if turn_done && !message.is_streaming() {
            let id = message.id.clone();
            let hint = if message.role == Role::User {
                "Fork from here: a new chat with the conversation through this message’s reply"
            } else {
                "Fork from here: a new chat with the conversation up to this reply"
            };
            actions.push(
                meta_button(format!("chat-fork-{}", message.id).into(), "git-fork", hint, pal)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.fork_from(&id, window, cx)))
                    .into_any_element(),
            );
        }
        // Copy link (T3's "Copy prompt link"): a link that opens this chat at this message.
        if !message.is_streaming() {
            let (thread, title, sent) = (record.meta.id.clone(), record.meta.title.clone(), message.clone());
            actions.push(
                meta_button(format!("chat-copy-link-{}", message.id).into(), "link", "Copy link: opens this chat at this message", pal)
                    .relative()
                    .child(super::probe::probe(format!("chat-copy-link-{}", message.id)))
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        crate::chat::links::copy_message_link(&thread, &title, &sent, cx);
                    }))
                    .into_any_element(),
            );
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
        let stored: Vec<(String, Vec<u8>)> =
            images.iter().filter_map(|i| Some((i.name.clone(), std::fs::read(folder.join(&i.file)).ok()?))).collect();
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
    pub(super) fn render_rewind_card(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let id = self.rewinding.clone()?;
        let record = self.record(cx)?;
        let message = record.messages.iter().find(|m| m.id == id)?;
        let agent = record.provider().name();
        let plain = chat_model::context::plain_prompt(&message.text);
        let preview = if plain.chars().count() > 140 {
            format!("{}…", plain.chars().take(137).collect::<String>())
        } else if plain.is_empty() {
            "Your message".into()
        } else {
            plain
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .min_w_0()
            .child(div().text_style(::ui::Type::Caption).font_weight(FontWeight::MEDIUM).text_color(pal.warning).child("Rewind to before this message?"))
            .child(div().text_color(pal.document_foreground).child(format!("“{preview}”")))
            .child(div().text_style(::ui::Type::Caption).text_color(pal.muted_foreground).child(format!(
                "It and everything after it leave this chat, its note and {agent}’s memory, and the message comes back to the composer to edit. Files {agent} changed stay as they are."
            )));
        Some(
            ::ui::Banner::new("chat-rewind")
                .tone(::ui::Tone::Warning)
                .spacious()
                .icon(::ui::Icon::new("rotate-ccw").size_px(px(16.)).color(pal.warning))
                .content(content)
                .action(::ui::Button::new("chat-rewind-cancel").label("Cancel").outline().xsmall().on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.rewinding = None;
                        cx.notify();
                    },
                )))
                .action(
                    ::ui::Button::new("chat-rewind-confirm")
                        .label("Rewind")
                        .primary()
                        .xsmall()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.rewind_to(&id, cx))),
                ),
        )
    }
}
