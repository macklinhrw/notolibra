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

use super::ChatPane;
use super::follow_up::SendAction;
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

/// A queued message being edited in place (T3's `queuedMessageEdit`,
/// `7561c2e63`, `dd2842f23`, `07066c040`): it stays queued, marked, while
/// the composer holds its text; Save puts the text back in its place,
/// Cancel leaves it as it was, and the draft the composer held comes back
/// either way. If it is sent first, editing ends and what was typed stays.
#[derive(Clone)]
pub(super) struct QueueEdit {
    pub id: String,
    /// The text it had when editing began.
    original: String,
    /// The composer's draft, put aside, with its pictures and files.
    draft: String,
    images: Vec<super::context::ImageDraft>,
    files: Vec<super::attach::FileDraft>,
}

impl ChatPane {
    /// The composer's message as a queued item: chips captured and images
    /// stored now, as they would be on sending. `None` (with the error
    /// shown) when it can't be.
    pub(super) fn composer_item(&mut self, cx: &mut Context<Self>) -> Option<QueuedMessage> {
        let text = self.composer.read(cx).text().trim().to_owned();
        let thread = self.thread.clone()?;
        if text.is_empty() && !self.has_images() {
            return None;
        }
        if let Err(error) = super::paste::check_length(&text) {
            self.error = Some(error);
            cx.notify();
            return None;
        }
        let (context, images) = match self.take_context(&thread, &text, cx) {
            Ok(taken) => taken,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return None;
            }
        };
        let files = match self.take_files(&thread, cx) {
            Ok(files) => files,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return None;
            }
        };
        let workspace = self.with_proposal_outcome(&thread, self.workspace_state(cx), cx);
        Some(QueuedMessage { id: uuid::Uuid::new_v4().to_string(), text, context, workspace, images, files, compact: false })
    }

    /// The composer's message went (queued or steered): it empties.
    pub(super) fn composer_sent(&mut self, cx: &mut Context<Self>) {
        self.clear_context();
        self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        self.draft_changed(cx);
    }

    /// Enter while a reply runs (follow-ups on Queue): the composer's text
    /// is queued behind it.
    pub(super) fn queue_composer(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.composer_item(cx) else { return };
        let Some(thread) = self.thread.clone() else { return };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Queue { thread, item }, cx));
        self.error = update.errors.last().cloned();
        if self.error.is_none() {
            self.composer_sent(cx);
        }
        cx.notify();
    }

    fn queued(&self, cx: &App) -> Vec<QueuedMessage> {
        self.record(cx).map(|r| r.meta.queued.clone()).unwrap_or_default()
    }

    /// Whether a queued message is being edited in the composer.
    pub(super) fn queue_editing(&self) -> bool {
        self.queue_edit.is_some()
    }

    /// The queued message being edited (for the checks and the queue's rows).
    pub fn queue_edit_for_test(&self) -> Option<String> {
        self.queue_edit.as_ref().map(|e| e.id.clone())
    }

    /// Edit: the queued message's text comes into the composer to change
    /// in place; it stays queued meanwhile. Not while the composer holds a
    /// question's answer (T3 `fe507c5a1`).
    pub fn edit_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.answering() {
            return;
        }
        let Some(item) = self.queued(cx).into_iter().find(|q| q.id == id).filter(|q| !q.compact) else { return };
        // Another edit ends first, saved.
        if self.queue_edit.as_ref().is_some_and(|e| e.id != id) {
            self.save_queue_edit(cx);
        }
        if self.queue_edit.is_some() {
            return;
        }
        let draft = self.composer.read(cx).text().to_owned();
        self.add_records(item.context.clone());
        // The draft's pictures and files wait with it (the message keeps its own).
        let images = std::mem::take(&mut self.composing.images);
        let files = std::mem::take(&mut self.composing.files);
        self.queue_edit = Some(QueueEdit { id: item.id.clone(), original: item.text.clone(), draft, images, files });
        self.put_composer(&item.text, cx);
        cx.notify();
    }

    /// ✓ Save: the queued message takes the composer's text, keeping its
    /// place, images and files; the draft comes back.
    pub fn save_queue_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.queue_edit.clone() else { return };
        let text = self.composer.read(cx).text().trim().to_owned();
        let Some(thread) = self.thread.clone() else { return };
        let queued = self.queued(cx);
        let Some(at) = queued.iter().position(|q| q.id == edit.id) else { return self.end_queue_edit(cx) };
        if text.is_empty() {
            // Emptied: it leaves the queue, as T3's Save of nothing does.
            let id = edit.id.clone();
            self.hub.update(cx, |hub, cx| hub.command(Command::Unqueue { thread, id }, cx));
            return self.end_queue_edit_with(None, cx);
        }
        if let Err(error) = super::paste::check_length(&text) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        if text != edit.original.trim() {
            let mut item = queued[at].clone();
            item.context = self.capture_records(&text, cx);
            item.text = text;
            let before = queued.get(at + 1).map(|q| q.id.clone());
            let id = item.id.clone();
            self.hub.update(cx, |hub, cx| {
                hub.command(Command::Unqueue { thread: thread.clone(), id: id.clone() }, cx);
                hub.command(Command::Queue { thread: thread.clone(), item }, cx);
                hub.command(Command::Requeue { thread, id, before }, cx);
            });
        }
        self.end_queue_edit_with(None, cx);
    }

    /// Cancel: the queued message stays as it was; the draft comes back.
    pub fn cancel_queue_edit(&mut self, cx: &mut Context<Self>) {
        self.end_queue_edit_with(None, cx);
    }

    /// The message being edited was sent (or removed) meanwhile: editing
    /// ends, and what was typed into it stays in the composer after the draft.
    fn end_queue_edit(&mut self, cx: &mut Context<Self>) {
        let typed = self.queue_edit.as_ref().map(|e| e.original.trim().to_owned());
        let text = self.composer.read(cx).text().trim().to_owned();
        let kept = (Some(&text) != typed.as_ref() && !text.is_empty()).then_some(text);
        self.end_queue_edit_with(kept, cx);
    }

    fn end_queue_edit_with(&mut self, kept: Option<String>, cx: &mut Context<Self>) {
        let Some(edit) = self.queue_edit.take() else { return };
        self.composing.images.extend(edit.images);
        self.composing.files.extend(edit.files);
        let text = match kept {
            Some(kept) if !edit.draft.trim().is_empty() => format!("{}\n\n{kept}", edit.draft.trim_end()),
            Some(kept) => kept,
            None => edit.draft,
        };
        self.put_composer(&text, cx);
        self.draft_changed(cx);
        cx.notify();
    }

    /// The composer holds `text`, the caret at its end.
    fn put_composer(&mut self, text: &str, cx: &mut Context<Self>) {
        self.composer.update(cx, |editor, cx| {
            editor.set_text(String::new(), cx);
            editor.replace_range(0, 0, text, cx);
        });
    }

    /// Ends an edit whose message left the queue (each update).
    pub(super) fn sync_queue_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.queue_edit.as_ref() else { return };
        if !self.queued(cx).iter().any(|q| q.id == edit.id) {
            self.end_queue_edit(cx);
        }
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
        // Not into a question's answer (T3 `fe507c5a1`): it waits until the question ends.
        if self.answering() {
            return;
        }
        let held = self.hub.read(cx).service.engine().thread(&thread).is_some_and(|t| t.held && !t.record.meta.queued.is_empty());
        if !held {
            return;
        }
        self.save_queue_edit(cx);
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
        if self.queue_editing() {
            return false;
        }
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
        if key == "up" && m.alt && !m.platform && !m.shift && !m.control && !self.answering() && !self.queue_editing() {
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

    /// Cancel and Save in place of Send while a queued message is edited.
    pub(super) fn render_queue_edit_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.queue_edit.as_ref()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    ::ui::Button::new("chat-queue-edit-cancel")
                        .label("Cancel")
                        .ghost()
                        .small()
                        .tooltip("Keep the queued message as it was (Esc)")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_queue_edit(cx))),
                )
                .child(
                    ::ui::Button::new("chat-queue-edit-save")
                        .icon("check")
                        .label("Save")
                        .primary()
                        .small()
                        .tooltip("Save the queued message (↩)")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save_queue_edit(cx))),
                )
                .into_any_element(),
        )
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
            let action = self.busy_send_action(cx);
            let off = empty || !ready;
            let tip = match action {
                SendAction::Send if self.compacts_first(cx) => "Compact and send".to_owned(),
                SendAction::Send => "Send".to_owned(),
                SendAction::Queue => format!("Queue: sends when {agent} finishes this reply"),
                SendAction::Steer => format!("Steer: sends into the reply {agent} is writing"),
            };
            let send = round("chat-send").tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx));
            let send = if off {
                send.bg(pal.foreground.opacity(0.12))
                    .child(::ui::Icon::new(action.icon()).size(::ui::IconSize::Md).color(pal.muted_foreground))
            } else {
                send.bg(pal.primary)
                    .shadow(vec![::ui::Elevation::rim_flush(gpui_kit::white(), 0.16), contact.clone()])
                    .cursor_pointer()
                    .hover(move |s| s.bg(pal.primary_hover))
                    .active({
                        let pushed = pushed.clone();
                        move |s| s.shadow(vec![pushed.clone()])
                    })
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
