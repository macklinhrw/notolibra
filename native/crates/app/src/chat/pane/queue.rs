//! Queued follow-ups and steering (`ChatPane.tsx`'s queue; after T3 Code's
//! queued follow-ups and Steer, upstream ff1db03, MIT).
//!
//! A message sent while the agent replies waits, shown above the composer,
//! and goes out when the reply ends; Steer sends it now, into the reply
//! (Codex `turn/steer`, Claude a `priority: "next"` message). The queue is
//! kept with the chat; after Stop, a failure or a restart it comes back to
//! the composer instead of sending by itself.

use super::{ChatPane, Pal};
use crate::icons;
use chat_model::*;
use gpui_kit::{prelude::FluentBuilder as _, *};

impl ChatPane {
    /// Enter while a reply runs: the composer's text is queued behind it.
    pub(super) fn queue_composer(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().trim().to_owned();
        let Some(thread) = self.thread.clone() else { return };
        if text.is_empty() && !self.has_images() {
            return;
        }
        // Chips are captured and images stored now, as they would be on sending.
        let (context, images) = match self.take_context(&thread, &text, cx) {
            Ok(taken) => taken,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let item = QueuedMessage { id: uuid::Uuid::new_v4().to_string(), text, context, workspace: None, images, compact: false };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Queue { thread, item }, cx));
        self.error = update.errors.last().cloned();
        if self.error.is_none() {
            self.clear_context();
            self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        }
        cx.notify();
    }

    fn queued(&self, cx: &App) -> Vec<QueuedMessage> {
        self.record(cx).map(|r| r.meta.queued.clone()).unwrap_or_default()
    }

    /// Edit: the queued message goes back to the composer.
    pub fn edit_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        if let Some(item) = self.queued(cx).into_iter().find(|q| q.id == id)
            && !item.compact
        {
            self.restore_draft(&item.text, &item.context, &item.images, cx);
        }
        let id = id.to_owned();
        self.hub.update(cx, |hub, cx| hub.command(Command::Unqueue { thread, id }, cx));
        cx.notify();
    }

    /// Steer: the queued message goes now, into the reply under way.
    pub fn steer_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let id = id.to_owned();
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::SteerQueued { thread, id }, cx));
        self.error = update.errors.last().cloned();
        cx.notify();
    }

    /// A held queue (after Stop, a failure or a restart) comes back to the composer.
    pub(super) fn restore_held(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let held = self.hub.read(cx).service.engine().thread(&thread).is_some_and(|t| t.held && !t.record.meta.queued.is_empty());
        if !held {
            return;
        }
        for item in self.queued(cx) {
            if !item.compact {
                self.restore_draft(&item.text, &item.context, &item.images, cx);
            }
            let (thread, id) = (thread.clone(), item.id.clone());
            self.hub.update(cx, |hub, cx| hub.command(Command::Unqueue { thread, id }, cx));
        }
    }

    /// The queue above the composer: each with Edit and Steer (Cancel for a compaction).
    pub(super) fn render_queue(&self, pal: Pal, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(record) = self.record(cx) else { return Vec::new() };
        let agent = record.provider().name();
        let compacting = record.running_turn().is_some_and(|t| t.kind == Some(TurnKind::Compaction));
        let button = |id: SharedString, label: &str, icon: Option<&str>, color: Hsla| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(4.))
                .flex_none()
                .px(px(6.))
                .py(px(2.))
                .rounded(px(5.))
                .text_size(px(12.))
                .text_color(color)
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .when_some(icon.map(str::to_owned), |d, icon| d.child(icons::icon(&icon, 13., color)))
                .child(label.to_owned())
        };
        record
            .meta
            .queued
            .clone()
            .into_iter()
            .map(|item| {
                let (icon, label) = if item.compact {
                    ("minimize-2", "Queued: compact context".to_owned())
                } else {
                    let plain = chat_model::context::plain_prompt(&item.text);
                    let first: String = plain.lines().next().unwrap_or("").chars().take(120).collect();
                    let shown = if first.is_empty() { format!("{} {}", item.images.len(), if item.images.len() == 1 { "image" } else { "images" }) } else { first };
                    ("clock-3", format!("Queued: {shown}"))
                };
                let id = item.id.clone();
                let mut row = div()
                    .mb(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(pal.border)
                    .bg(pal.pane)
                    .text_size(px(13.))
                    .child(icons::icon(icon, 14., pal.muted))
                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_color(pal.secondary).child(label));
                let edit_id = id.clone();
                row = row.child(button(format!("chat-queued-edit-{id}").into(), if item.compact { "Cancel" } else { "Edit" }, None, pal.text).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.edit_queued(&edit_id, cx))));
                if !item.compact && !compacting && record.meta.status.busy() {
                    let steer_id = id.clone();
                    row = row.child(
                        button(format!("chat-queued-steer-{id}").into(), "Steer", Some("corner-down-right"), pal.accent)
                            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(format!("Send now, into the reply {agent} is writing")).build(window, cx))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.steer_queued(&steer_id, cx))),
                    );
                }
                row.into_any_element()
            })
            .collect()
    }

    /// Send, Queue (while a reply runs and there's text) and Stop.
    pub(super) fn render_send_buttons(&self, pal: Pal, busy: bool, empty: bool, ready: bool, cx: &mut Context<Self>) -> Div {
        let agent = self.settings(cx).provider().name();
        let round = |id: &'static str| div().id(id).flex().items_center().justify_center().size(px(30.)).rounded_full().cursor_pointer();
        let mut buttons = div().flex().items_center().gap(px(6.));
        if !busy || !empty {
            buttons = buttons.child(
                round("chat-send")
                    .bg(pal.accent)
                    .when(empty || !ready, |d| d.opacity(0.35))
                    .child(icons::icon("arrow-up", 16., pal.accent_ink))
                    .when(busy, move |d| d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(format!("Queue: sends when {agent} finishes this reply")).build(window, cx)))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send(window, cx))),
            );
        }
        if busy {
            buttons = buttons.child(
                round("chat-stop")
                    .bg(mix(pal.danger, pal.surface, 0.85))
                    .child(div().size(px(10.)).rounded(px(2.)).bg(pal.surface))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop(cx))),
            );
        }
        buttons
    }
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    super::mix(a, b, t)
}
