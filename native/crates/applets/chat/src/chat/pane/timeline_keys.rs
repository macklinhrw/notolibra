//! The chat's timeline in Vim mode (docs/keymaps.md → Chat;
//! docs/research/keymaps.md §5.6): with focus on the chat rather than its
//! composer (a second Escape from the composer's normal mode, or `k` on its
//! first line), `j` `k` scroll (⌃E ⌃Y too), `d` `u` (⌃D ⌃U) half a page,
//! `]m` `[m` go from message to message, `gg` `G` to the first and last,
//! `yy` copies the current message (else the one at the top of the view),
//! and `i` `a` go back to the composer.
//! The current message has an accent bar beside it. Every chat embedded in
//! another applet (the Learn tutor) is this `ChatPane`, so it has the same
//! keys, and `vim_layer::table::NORMAL_VIEWS` keeps Learn's own letters out.

use super::{ChatPane, Row};
use gpui_kit::*;

actions!(
    chat_pane,
    [
        NextMessage,
        PreviousMessage,
        FirstMessage,
        LastMessage,
        CopyMessage,
        ScrollChatDown,
        ScrollChatUp,
        HalfPageChatDown,
        HalfPageChatUp,
        StopReply,
        EditLastQueued,
        ChatBack,
        ChatForward
    ]
);

/// The chats viewed before and after the one shown: Back and Forward go
/// through them as a browser's history does (docs/keymaps.md → Chat).
#[derive(Debug, Default)]
pub struct ChatHistory {
    back: Vec<String>,
    forward: Vec<String>,
    /// Back or Forward is opening a chat: it records nothing.
    traversing: bool,
}

impl ChatHistory {
    /// The pane is leaving chat `from` for another.
    pub fn left(&mut self, from: Option<String>) {
        if self.traversing {
            return;
        }
        if let Some(from) = from {
            self.back.retain(|id| *id != from);
            self.back.push(from);
            if self.back.len() > 50 {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    /// The chat to show going back (`back`) or forward from `here`.
    pub fn step(&mut self, back: bool, here: Option<&str>) -> Option<String> {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        let target = from.pop()?;
        if let Some(here) = here {
            to.push(here.to_owned());
        }
        Some(target)
    }
}

/// `j` `k`: Vimium's step.
const SCROLL_STEP: f32 = 60.;

impl ChatPane {
    /// The timeline's messages, in order: (message id, its first row).
    fn timeline_messages(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for (ix, row) in self.rows.iter().enumerate() {
            let id = match row {
                Row::User(id) | Row::Assistant(id, _) => id,
                _ => continue,
            };
            if out.last().is_none_or(|(last, _)| last != id) {
                out.push((id.clone(), ix));
            }
        }
        out
    }

    /// The current message (`j` `k` move it), if it is still in the chat.
    pub(super) fn timeline_current(&self) -> Option<&str> {
        self.vim_message.as_deref()
    }

    /// Moves the current message by `step` (`i64::MIN` the first, `i64::MAX`
    /// the last); with none yet, `j` starts at the first in view, `k` at
    /// the last in view.
    fn step_message(&mut self, step: i64, cx: &mut Context<Self>) {
        let messages = self.timeline_messages();
        if messages.is_empty() {
            return;
        }
        let at = self.vim_message.as_ref().and_then(|id| messages.iter().position(|(m, _)| m == id));
        let last = messages.len() as i64 - 1;
        let next = match (at, step) {
            (_, i64::MIN) => 0,
            (_, i64::MAX) => last,
            (Some(at), step) => (at as i64 + step).clamp(0, last),
            // Nothing current: from the message in view.
            (None, step) => {
                let top = self.list.logical_scroll_top().item_ix;
                let first = messages.iter().position(|(_, row)| *row >= top).unwrap_or(last as usize) as i64;
                if step > 0 { first } else { (first + step + 1).clamp(0, last) }
            }
        } as usize;
        let (id, row) = messages[next].clone();
        // `gg` and `G`: the very top and the very bottom (which follows new
        // messages again), not the first row of the last message, which
        // left a long last message's end out of view.
        let edge = match step {
            i64::MIN => Some(true),
            i64::MAX => Some(false),
            _ => None,
        };
        let old = self.vim_message.replace(id);
        // The bar moves: those rows draw again.
        if let Some(old_row) = old.and_then(|old| messages.iter().find(|(m, _)| *m == old).map(|(_, r)| *r)) {
            self.list.remeasure_items(old_row..old_row + 1);
        }
        self.list.remeasure_items(row..row + 1);
        self.key_scroll.stop();
        match edge {
            Some(true) => self.list.scroll_to(gpui_kit::ListOffset { item_ix: 0, offset_in_item: px(0.) }),
            Some(false) => self.list.scroll_to_end(),
            None => self.list.scroll_to_reveal_item(row),
        }
        cx.notify();
    }

    /// `j` `k` `d` `u`: scrolls the timeline smoothly
    /// (`app_core::key_scroll`): `pages` of the viewport, or `SCROLL_STEP`s
    /// when `pages` is 0.
    fn scroll_timeline(&mut self, lines: f32, pages: f32, window: &mut Window, cx: &mut Context<Self>) {
        let distance = if pages != 0. { self.list.viewport_bounds().size.height * pages } else { px(SCROLL_STEP * lines) };
        app_core::key_scroll::scroll(self, point(px(0.), distance), window, cx);
    }

    /// `yy`: the current message's text (its Markdown) to the clipboard;
    /// with none current, the first message in view.
    fn copy_current_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let in_view = || {
            let top = self.list.logical_scroll_top().item_ix;
            let messages = self.timeline_messages();
            messages.iter().rev().find(|(_, row)| *row <= top).or(messages.first()).map(|(id, _)| id.clone())
        };
        let Some(id) = self.vim_message.clone().or_else(in_view) else {
            cx.propagate();
            return;
        };
        let Some(message) = self.record(cx).and_then(|r| r.messages.iter().find(|m| m.id == id)).cloned() else { return };
        // The message menu's Copy (its check mark included).
        self.copy_message(&message, cx);
        crate::vim_layer::say("Copied the message", window, cx);
    }

    pub(super) fn timeline_listeners(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        // ⌘. and Vim's ⌃C (the timeline, the composer's normal mode): Stop.
        root.on_action(cx.listener(|this, _: &StopReply, _, cx| this.stop(cx)))
            .on_action(cx.listener(|this, _: &super::session::RestartSession, _, cx| this.restart_session(cx)))
            .on_action(cx.listener(|this, _: &super::session::ShowUsage, window, cx| this.open_usage(window, cx)))
            // `Space e q` (⌥↑ at the composer's start): the last queued
            // message back to the composer, to edit.
            .on_action(cx.listener(|this, _: &EditLastQueued, window, cx| {
                if this.edit_last_queued(cx) {
                    window.focus(&this.composer.focus_handle(cx), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextMessage, _, cx| this.step_message(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousMessage, _, cx| this.step_message(-1, cx)))
            .on_action(cx.listener(|this, _: &FirstMessage, _, cx| this.step_message(i64::MIN, cx)))
            .on_action(cx.listener(|this, _: &LastMessage, _, cx| this.step_message(i64::MAX, cx)))
            .on_action(cx.listener(|this, _: &CopyMessage, window, cx| this.copy_current_message(window, cx)))
            .on_action(cx.listener(|this, _: &ScrollChatDown, window, cx| this.scroll_timeline(1., 0., window, cx)))
            .on_action(cx.listener(|this, _: &ScrollChatUp, window, cx| this.scroll_timeline(-1., 0., window, cx)))
            .on_action(cx.listener(|this, _: &HalfPageChatDown, window, cx| this.scroll_timeline(0., 0.5, window, cx)))
            .on_action(cx.listener(|this, _: &HalfPageChatUp, window, cx| this.scroll_timeline(0., -0.5, window, cx)))
            .on_action(cx.listener(|this, _: &ChatBack, window, cx| this.chat_history(true, window, cx)))
            .on_action(cx.listener(|this, _: &ChatForward, window, cx| this.chat_history(false, window, cx)))
    }

    /// Back or forward through the chats this pane showed.
    fn chat_history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.thread.clone();
        let Some(id) = self.nav.step(back, here.as_deref()) else {
            crate::vim_layer::say(if back { "No chat to go back to" } else { "No chat to go forward to" }, window, cx);
            return;
        };
        self.nav.traversing = true;
        self.open_thread(Some(id), cx);
        self.nav.traversing = false;
    }

    /// The chats Back would show, newest last, for checks.
    pub fn chat_history_for_test(&self) -> Vec<String> {
        self.nav.back.clone()
    }

    /// The timeline's scroll offset and its furthest, for checks.
    pub fn timeline_scroll_for_test(&self) -> (f32, f32) {
        self.timeline_offset()
    }

    /// How far down the timeline is scrolled, and how far it can be, as of
    /// the last layout.
    fn timeline_offset(&self) -> (f32, f32) {
        (-f32::from(self.list.scroll_px_offset_for_scrollbar().y), f32::from(self.list.max_offset_for_scrollbar().y))
    }

    /// The current message's id and the number of messages, for checks.
    pub fn timeline_for_test(&self) -> (Option<String>, usize) {
        (self.vim_message.clone(), self.timeline_messages().len())
    }
}

impl app_core::key_scroll::KeyScrolled for ChatPane {
    fn key_scroll(&mut self) -> &mut app_core::key_scroll::KeyScroll {
        &mut self.key_scroll
    }

    /// The list clamps its end only when laid out, so an edge is read from
    /// the last layout: at the top or bottom, a step that way moves nothing.
    fn scroll_view(&mut self, delta: Point<Pixels>, _: &mut Window, cx: &mut Context<Self>) -> Point<Pixels> {
        let (offset, max) = self.timeline_offset();
        let blocked = (delta.y < px(0.) && offset <= 0.5) || (delta.y > px(0.) && offset >= max - 0.5);
        if blocked {
            return point(px(0.), px(0.));
        }
        self.list.scroll_by(delta.y);
        cx.notify();
        delta
    }
}
