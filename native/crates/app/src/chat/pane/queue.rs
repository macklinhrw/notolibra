//! Queued follow-ups and steering (`ChatPane.tsx`'s queue; after T3 Code's
//! queued follow-ups and Steer, upstream ff1db03, MIT).
//!
//! A message sent while the agent replies waits, shown at the end of the
//! timeline (`status`, since October 28, 2026, T3 Code's bd3287b64; before,
//! a banner on the composer), and goes out when the reply ends; Send now
//! steers it into the reply (Codex `turn/steer`, Claude a `priority:
//! "next"` message), or past a compaction, which stops. The queue is
//! kept with the chat; after Stop, a failure or a restart it comes back to
//! the composer instead of sending by itself.

use super::{ChatPane};
use chat_model::*;
use gpui_kit::{prelude::FluentBuilder as _, *};

/// A queued message being dragged to a new place.
#[derive(Clone)]
pub(super) struct QueuedDrag {
    pub(super) id: String,
}

/// Whether all the queue shows, and where a dragged message would land.
#[derive(Default)]
pub(super) struct QueueView {
    /// Past three, all of them (T3's "Show all N queued").
    pub show_all: bool,
    pub drop: Option<usize>,
    /// The message being dragged.
    pub dragging: Option<String>,
}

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
        let files = match self.take_files(&thread, cx) {
            Ok(files) => files,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let workspace = self.workspace_state(cx);
        let item = QueuedMessage { id: uuid::Uuid::new_v4().to_string(), text, context, workspace, images, files, compact: false };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Queue { thread, item }, cx));
        self.error = update.errors.last().cloned();
        if self.error.is_none() {
            self.clear_context();
            self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
            self.draft_changed(cx);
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
            self.restore_files(&item.files, cx);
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
                self.restore_files(&item.files, cx);
            }
            let (thread, id) = (thread.clone(), item.id.clone());
            self.hub.update(cx, |hub, cx| hub.command(Command::Unqueue { thread, id }, cx));
        }
    }

    /// Remove: the queued message leaves the queue unsent.
    pub fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let id = id.to_owned();
        self.hub.update(cx, |hub, cx| hub.command(Command::Unqueue { thread, id }, cx));
        cx.notify();
    }

    /// Moves a queued message to position `to` of the queue as it stands
    /// (`len` for the end).
    pub fn move_queued(&mut self, id: &str, to: usize, cx: &mut Context<Self>) {
        let Some(thread) = self.thread.clone() else { return };
        let queued = self.queued(cx);
        let Some(from) = queued.iter().position(|q| q.id == id) else { return };
        if to == from || to == from + 1 {
            return;
        }
        let before = queued.get(to).map(|q| q.id.clone());
        let id = id.to_owned();
        self.hub.update(cx, |hub, cx| hub.command(Command::Requeue { thread, id, before }, cx));
        cx.notify();
    }

    /// ⇧⌘↩ in the composer: Steer with the first queued message (T3's
    /// key; elsewhere, and with nothing queued, it stays Keep open).
    pub(super) fn steer_first(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(first) = self.queued(cx).into_iter().find(|q| !q.compact) else { return false };
        if self.can_steer(cx) {
            self.steer_queued(&first.id, cx);
        }
        true
    }

    /// The last queued message back to the composer to edit (`Space e q`):
    /// false with nothing queued.
    pub(super) fn edit_last_queued(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(last) = self.queued(cx).into_iter().rev().find(|q| !q.compact) else { return false };
        self.edit_queued(&last.id, cx);
        true
    }

    /// ⌥↑ at the composer's start takes the last queued message back to edit (T3's key).
    pub(super) fn queue_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let (key, m) = (event.keystroke.key.as_str(), &event.keystroke.modifiers);
        let queued = self.queued(cx);
        if key == "up" && m.alt && !m.platform && !m.shift && !m.control {
            let at_start = self.composer.read(cx).selection().head == 0;
            let Some(last) = queued.iter().rev().find(|q| !q.compact).filter(|_| at_start) else { return false };
            let id = last.id.clone();
            self.edit_queued(&id, cx);
            return true;
        }
        false
    }

    /// A reply or a compaction runs: a queued message can go now (into
    /// the reply, or past the compaction, which stops; T3 ad068d7c9).
    fn can_steer(&self, cx: &App) -> bool {
        self.record(cx).is_some_and(|r| r.meta.status.busy())
    }

    /// Send, Queue (while a reply runs and there's text) and Stop.
    pub(super) fn render_send_buttons(&self, pal: ::ui::Colors, busy: bool, empty: bool, ready: bool, cx: &mut Context<Self>) -> Div {
        let agent = self.settings(cx).provider().name();
        let round = |id: &'static str| div().id(id).flex().items_center().justify_center().size(px(30.)).rounded_full().cursor_pointer();
        let mut buttons = div().flex().items_center().gap(px(6.));
        if !busy || !empty {
            buttons = buttons.child(
                round("chat-send")
                    .bg(pal.accent)
                    .when(empty || !ready, |d| d.opacity(0.35))
                    .child(::ui::Icon::new("arrow-up").color(pal.accent_foreground))
                    .when(busy, move |d| d.tooltip(move |window, cx| ::ui::Tip::new(format!("Queue: sends when {agent} finishes this reply")).build(window, cx)))
                    .when(!busy && self.compacts_first(cx), |d| d.tooltip(|window, cx| ::ui::Tip::new("Compact and send").build(window, cx)))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send(window, cx))),
            );
        }
        if busy {
            buttons = buttons.child(
                round("chat-stop")
                    .bg(mix(pal.danger, pal.document, 0.85))
                    .child(div().size(px(10.)).rounded(px(2.)).bg(pal.document))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop(cx))),
            );
        }
        buttons
    }
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    super::mix(a, b, t)
}
