//! What sending does while a reply runs, and which key sends (T3 Code
//! `67eebaca2`: `followUpBehavior`, default steer, `settings.ts:474`;
//! `sendShortcut`, `settings.ts:471`; `composer.sendAlternate` ⌘↩,
//! `keybindings.ts:184`; `composerRequiresModifier`, `composer-logic.ts`).
//!
//! - Settings → Chat, "While a reply runs, Enter": Steer (the default)
//!   sends the message into the reply under way, Queue keeps it for when
//!   the reply ends. ⌘↩ does the other for one message. During a
//!   compaction a message always waits behind it (a steer would stop the
//!   compaction you asked for); the app's own quiet compaction is skipped as
//!   before (`engine::idle`).
//! - "Send with": Enter, ⌘↩ once the prompt has more than one line, or ⌘↩
//!   always. Where ⌘↩ sends, ⇧⌘↩ does the other follow-up action (T3's
//!   wording); otherwise ⇧⌘↩ steers the first queued message, as before.
//! - Enter inside a fenced code block starts a new line (T3's composer.md
//!   "Enter in a code block starts a new line").
//!
//! [`ChatPane::busy_send_action`] tells the Send button what it does now.

use super::*;
use note_model::settings::{FollowUp, SendShortcut};

/// What Send (or the send key) does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendAction {
    /// No reply runs: the message goes.
    Send,
    /// A reply runs: the message waits for it to end.
    Queue,
    /// A reply runs: the message goes into it now.
    Steer,
}

impl SendAction {
    /// The Send button's icon (T3: `ArrowUp`, `ListPlus`, `CornerUpRight`).
    pub fn icon(self) -> &'static str {
        match self {
            SendAction::Send => "arrow-up",
            SendAction::Queue => "list-plus",
            SendAction::Steer => "corner-up-right",
        }
    }

    /// ⌘↩'s action while a reply runs: the other one.
    pub fn opposite(self) -> SendAction {
        match self {
            SendAction::Send => SendAction::Send,
            SendAction::Queue => SendAction::Steer,
            SendAction::Steer => SendAction::Queue,
        }
    }
}

/// Whether the caret at byte `caret` of `text` is inside a fenced code
/// block: the fences on the lines before it, and its own line up to it,
/// open and close one (``` or ~~~, up to three spaces in, closed by the
/// same character at least as long).
pub fn in_code_fence(text: &str, caret: usize) -> bool {
    let mut caret = caret.min(text.len());
    while !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let before = &text[..caret];
    let mut open: Option<(char, usize)> = None;
    for line in before.split('\n') {
        let trimmed = line.trim_start_matches(' ');
        if line.len() - trimmed.len() > 3 {
            continue;
        }
        let Some(mark) = trimmed.chars().next().filter(|c| *c == '`' || *c == '~') else { continue };
        let run = trimmed.chars().take_while(|c| *c == mark).count();
        if run < 3 {
            continue;
        }
        match open {
            None => open = Some((mark, run)),
            Some((m, n)) if m == mark && run >= n && trimmed[run * mark.len_utf8()..].trim().is_empty() => open = None,
            Some(_) => {}
        }
    }
    open.is_some()
}

impl ChatPane {
    /// A reply (or a compaction you started) runs, so a message can't go
    /// as a new turn; the app's own quiet compaction doesn't count.
    fn reply_running(&self, cx: &App) -> bool {
        self.record(cx).is_some_and(|r| r.meta.status.busy()) && !self.quiet_compaction(cx)
    }

    /// What Send and the send key do now: Send when nothing runs, else
    /// Settings → Chat's follow-up action (Queue during a compaction).
    pub fn busy_send_action(&self, cx: &App) -> SendAction {
        if !self.reply_running(cx) {
            return SendAction::Send;
        }
        if self.record(cx).and_then(|r| r.running_turn()).is_some_and(ChatTurn::is_compaction) {
            return SendAction::Queue;
        }
        match crate::appearance::settings(cx).chat_follow_up {
            FollowUp::Queue => SendAction::Queue,
            FollowUp::Steer => SendAction::Steer,
        }
    }

    /// The composer's text goes into the reply under way (T3's steer).
    pub(super) fn steer_composer(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.composer_item(cx) else { return };
        let Some(thread) = self.thread.clone() else { return };
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Steer { thread, item }, cx));
        self.error = update.errors.last().cloned();
        if self.error.is_none() {
            self.composer_sent(cx);
        }
        cx.notify();
    }

    /// The opposite of what Send does now, for one message (⌘↩ while a reply runs).
    pub fn send_opposite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.busy_send_action(cx).opposite() {
            SendAction::Send => self.send(window, cx),
            SendAction::Queue => self.queue_composer(cx),
            SendAction::Steer => self.steer_composer(cx),
        }
    }

    fn send_shortcut(&self, cx: &App) -> SendShortcut {
        crate::appearance::settings(cx).chat_send_shortcut
    }

    /// Enter in the composer (no menu open): sends, unless the caret is in
    /// a code block or the send key is ⌘↩ for this prompt. `false` leaves
    /// it to the editor (a new line).
    pub(super) fn enter_sends(&self, cx: &App) -> bool {
        let editor = self.composer.read(cx);
        if self.answering() || self.queue_editing() {
            return true;
        }
        if in_code_fence(editor.text(), editor.selection().head as usize) {
            return false;
        }
        !self.send_shortcut(cx).requires_modifier(editor.text())
    }

    /// ⌘↩ in the composer: sends where ⌘↩ is the send key; the other
    /// follow-up while a reply runs; else `false` (Insert blank line).
    pub(super) fn command_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.answering() || self.queue_editing() {
            self.send(window, cx);
            return true;
        }
        let text = self.composer.read(cx).text().to_owned();
        if self.send_shortcut(cx).requires_modifier(&text) {
            self.send(window, cx);
            return true;
        }
        if self.reply_running(cx) {
            self.send_opposite(window, cx);
            return true;
        }
        false
    }

    /// ⇧⌘↩ in the composer: where ⌘↩ sends this prompt, the other
    /// follow-up while a reply runs; else Steer with the first queued message.
    pub(super) fn shift_command_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.composer.read(cx).text().to_owned();
        if self.reply_running(cx)
            && !text.trim().is_empty()
            && self.send_shortcut(cx).requires_modifier(&text)
            && !self.answering()
            && !self.queue_editing()
        {
            self.send_opposite(window, cx);
            return true;
        }
        self.steer_first(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{SendAction, in_code_fence};

    #[test]
    fn finds_the_caret_inside_a_fence() {
        let text = "Look:\n```rust\nfn a() {}\n```\nafter";
        assert!(!in_code_fence(text, 5), "before the fence");
        assert!(in_code_fence(text, "Look:\n```rust".len()), "on the opening line");
        assert!(in_code_fence(text, "Look:\n```rust\nfn a()".len()), "inside");
        assert!(!in_code_fence(text, "Look:\n```rust\nfn a() {}\n```".len()), "after the closing fence");
        assert!(!in_code_fence(text, text.len()));
        // Unclosed: inside to the end; a shorter or other fence doesn't close it.
        assert!(in_code_fence("````\n```\nx", 10));
        assert!(in_code_fence("~~~\n```\nx", 9));
        // Indented four spaces is code, not a fence; inline backticks aren't one.
        assert!(!in_code_fence("    ```\nx", 9));
        assert!(!in_code_fence("Use `a` and ``b``", 17));
    }

    #[test]
    fn the_other_action() {
        assert_eq!(SendAction::Steer.opposite(), SendAction::Queue);
        assert_eq!(SendAction::Queue.opposite(), SendAction::Steer);
        assert_eq!(SendAction::Send.opposite(), SendAction::Send);
    }
}
