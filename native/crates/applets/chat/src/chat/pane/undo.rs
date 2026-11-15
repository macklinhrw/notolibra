//! Undo for the list's actions (T3 Code `67eebaca2`, `docs/user/thread-sidebar.md`
//! Undo; `f048a9b61`, `35b298a15`): pinning, unpinning, settling,
//! un-settling, snoozing or keeping a chat from settling shows a notice on
//! the composer, "Settled “Title” · Undo", for 8 seconds; Undo, or ⌘Z
//! while no text field has the keys, puts it back. A newer action replaces
//! the notice (its Undo expires). Deleting still asks first and has no Undo.

use super::*;
use chat_model::lifecycle::OrganizeAction;
use std::time::Instant;

/// How long a notice offers Undo.
pub const UNDO_FOR: Duration = Duration::from_secs(8);

/// The last action's notice: the chat, what it says, and what undoes it.
#[derive(Clone, Debug)]
pub(super) struct UndoNotice {
    pub chat: String,
    pub label: String,
    /// Run in order to undo (a drop can take two actions).
    pub undo: Vec<OrganizeAction>,
    pub at: Instant,
}

/// What undoes `action`, and how the notice says it.
pub fn inverse(action: OrganizeAction) -> (OrganizeAction, &'static str) {
    match action {
        OrganizeAction::Pin => (OrganizeAction::Unpin, "Pinned"),
        OrganizeAction::Unpin => (OrganizeAction::Pin, "Unpinned"),
        OrganizeAction::Settle => (OrganizeAction::Unsettle, "Settled"),
        OrganizeAction::Unsettle => (OrganizeAction::Settle, "Un-settled"),
        OrganizeAction::Snooze(_) => (OrganizeAction::Unsettle, "Snoozed"),
        OrganizeAction::AutoSettleOff => (OrganizeAction::AutoSettleOn, "Never settles by itself:"),
        OrganizeAction::AutoSettleOn => (OrganizeAction::AutoSettleOff, "Settles by itself again:"),
    }
}

impl ChatPane {
    /// `action` was taken on chat `id`: its notice offers Undo. Actions on
    /// the same chat within a moment (a drop's two) undo together.
    pub(super) fn note_undo(&mut self, id: &str, action: OrganizeAction, cx: &mut Context<Self>) {
        let (undo, verb) = inverse(action);
        let title =
            self.hub.read(cx).service.summaries().into_iter().find(|s| s.id == id).map(|s| s.title).unwrap_or_else(|| "the chat".into());
        let now = Instant::now();
        match self.undo.as_mut().filter(|n| n.chat == id && now.duration_since(n.at) < Duration::from_millis(100)) {
            Some(notice) => {
                notice.undo.insert(0, undo);
                notice.label = format!("{verb} “{title}”");
            }
            None => self.undo = Some(UndoNotice { chat: id.to_owned(), label: format!("{verb} “{title}”"), undo: vec![undo], at: now }),
        }
        self.undo_timer = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(UNDO_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.undo.as_ref().is_some_and(|n| n.at.elapsed() >= UNDO_FOR) {
                    this.undo = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Undo (the notice's button, or ⌘Z off the text fields).
    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        let Some(notice) = self.undo.take().filter(|n| n.at.elapsed() < UNDO_FOR) else { return };
        for action in notice.undo {
            self.list_command(&notice.chat, Command::Organize { thread: notice.chat.clone(), action }, cx);
        }
        cx.notify();
    }

    /// The notice's words (for the checks).
    pub fn undo_for_test(&self) -> Option<String> {
        self.undo.as_ref().map(|n| n.label.clone())
    }

    /// The notice, on the composer.
    pub(super) fn render_undo(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let notice = self.undo.as_ref()?;
        let content = div()
            .py(px(3.))
            .min_w_0()
            .text_color(pal.foreground)
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(notice.label.clone());
        Some(
            ::ui::Banner::new("chat-undo")
                .icon(::ui::Icon::new("undo-2").size_px(px(12.)).color(pal.muted_foreground))
                .content(content)
                .action(
                    ::ui::Button::new("chat-undo-button")
                        .label("Undo")
                        .xsmall()
                        .ghost()
                        .tooltip_with(crate::keymap::tip(::ui::Tip::new("Undo"), "chat::Undo", cx))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.undo_last(cx))),
                )
                .on_dismiss(
                    "Dismiss",
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.undo = None;
                        cx.notify();
                    }),
                ),
        )
    }
}
