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
use gpui_kit::*;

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

    /// What Send does now: send, or while a reply runs, queue (today's
    /// behaviour) or steer. One place decides, so a "follow-up" setting
    /// (steer or queue by default) changes the icon and tooltip with it.
    pub(super) fn send_action(&self, busy: bool) -> SendAction {
        if busy { SendAction::Queue } else { SendAction::Send }
    }

    /// Send, Queue (while a reply runs and there's text) and Stop (T3
    /// Code's `ComposerPrimaryActions` at 67eebaca2): 32 px circles. Send is
    /// the primary colour with a lit rim and a dark contact line, lighter
    /// under the pointer, pushed in when pressed; with nothing to send, a
    /// neutral 12 % fill and a muted arrow. Stop is the danger colour with a
    /// white square. Both have tooltips.
    pub(super) fn render_send_buttons(&self, pal: ::ui::Colors, busy: bool, empty: bool, ready: bool, cx: &mut Context<Self>) -> Div {
        let agent = self.settings(cx).provider().name();
        let contact = ::ui::Elevation::contact(0.24);
        let pushed = ::ui::Elevation::pressed();
        let round = |id: &'static str| div().id(id).flex().flex_none().items_center().justify_center().size(px(32.)).rounded_full();
        let mut buttons = div().flex().items_center().gap(px(6.));
        if !busy || !empty {
            let action = self.send_action(busy);
            let off = empty || !ready;
            let tip = match action {
                SendAction::Send if self.compacts_first(cx) => "Compact and send".to_owned(),
                SendAction::Send => "Send".to_owned(),
                SendAction::Queue => format!("Queue: sends when {agent} finishes this reply"),
                SendAction::Steer => format!("Steer: sends into the reply {agent} is writing"),
            };
            let send = round("chat-send").tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx));
            let send = if off {
                send.bg(pal.foreground.opacity(0.12)).child(::ui::Icon::new(action.icon()).size(::ui::IconSize::Md).color(pal.muted_foreground))
            } else {
                send.bg(pal.primary)
                    .shadow(vec![::ui::Elevation::rim_flush(gpui_kit::white(), 0.16), contact.clone()])
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.primary_hover))
                    .active({ let pushed = pushed.clone(); move |s| s.shadow(vec![pushed.clone()]) })
                    .child(::ui::Icon::new(action.icon()).size(::ui::IconSize::Md).color(pal.primary_foreground))
            };
            buttons = buttons.child(send.on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.send(window, cx))));
        }
        if busy {
            let stop_tip = crate::keymap::tip(::ui::Tip::new("Stop"), "chat::Stop", cx);
            buttons = buttons.child(
                round("chat-stop")
                    .bg(pal.danger.opacity(0.9))
                    .shadow(vec![::ui::Elevation::rim_flush(gpui_kit::white(), 0.16), contact])
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.danger))
                    .active(move |s| s.shadow(vec![pushed.clone()]))
                    .child(div().size(px(10.)).rounded(px(2.)).bg(gpui_kit::white()))
                    .tooltip(move |window, cx| stop_tip.build(window, cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop(cx))),
            );
        }
        buttons
    }
}

/// What the Send button does while a reply runs ([`ChatPane::send_action`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SendAction {
    Send,
    /// Sends when the reply finishes (T3's `ListPlus`).
    Queue,
    /// Sends into the running reply (T3's `CornerUpRight`).
    Steer,
}

impl SendAction {
    pub(crate) fn icon(self) -> &'static str {
        match self {
            SendAction::Send => "arrow-up",
            SendAction::Queue => "list-plus",
            SendAction::Steer => "corner-up-right",
        }
    }
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    super::mix(a, b, t)
}
