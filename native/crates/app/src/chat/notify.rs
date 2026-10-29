//! Chat notifications (docs/ai-chat.md, "Notifications"; after T3 Code's
//! `ThreadNotificationCoordinator` at upstream 3b95e7831): when a reply
//! finishes or fails, or the agent waits for an approval or an answer,
//! while that chat isn't on screen or the app is in the background, a
//! system notification and the chime, through Organize's notification sink
//! (a recorder in verification runs) and the Notifications settings.
//! Settings → Chat → "Tell me when a chat needs me" turns it off. Clicking
//! one brings the chat up (`OrganizeEvent::OpenChat`).

use super::ChatHub;
use crate::organize::sink::Posted;
use crate::workspace::PaneWorkspace;
use chat_model::*;
use chat_runtime::Update;
use gpui_kit::*;
use std::collections::HashMap;

/// What a notification is compared against: a chat's state when last seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seen {
    waiting: bool,
    question: bool,
    busy: bool,
    error: bool,
    completed_at: Option<Millis>,
}

#[derive(Default)]
pub struct Watch {
    seen: HashMap<String, Seen>,
}

/// The windows whose workspaces show chats (to tell whether one is on screen).
#[derive(Default)]
struct Screens(Vec<(WeakEntity<PaneWorkspace>, AnyWindowHandle)>);

impl Global for Screens {}

/// A workspace that hosts chat panes, in `window`.
pub fn register_screen(workspace: WeakEntity<PaneWorkspace>, window: AnyWindowHandle, cx: &mut App) {
    let screens = cx.default_global::<Screens>();
    screens.0.retain(|(w, _)| w.upgrade().is_some());
    if !screens.0.iter().any(|(w, h)| w == &workspace && *h == window) {
        screens.0.push((workspace, window));
    }
}

/// The workspace (and its window) showing `chat`, else the active window's,
/// else the first: where the app tools read tabs and open things.
pub fn workspace_for(chat: Option<&str>, cx: &App) -> Option<(Entity<PaneWorkspace>, AnyWindowHandle)> {
    let screens = cx.try_global::<Screens>()?;
    let live: Vec<(Entity<PaneWorkspace>, AnyWindowHandle)> = screens.0.iter().filter_map(|(w, h)| Some((w.upgrade()?, *h))).collect();
    chat.and_then(|chat| live.iter().find(|(w, _)| w.read(cx).shows_chat(chat, cx)).cloned())
        .or_else(|| cx.active_window().and_then(|active| live.iter().find(|(_, h)| *h == active).cloned()))
        .or_else(|| live.first().cloned())
}

/// Whether `thread` shows in a visible pane of the active window.
fn on_screen(thread: &str, cx: &App) -> bool {
    let Some(active) = cx.active_window() else { return false };
    let Some(screens) = cx.try_global::<Screens>() else { return false };
    screens.0.iter().any(|(workspace, window)| *window == active && workspace.upgrade().is_some_and(|w| w.read(cx).shows_chat(thread, cx)))
}

/// The title and kind of what happened, if it's worth telling.
fn change(before: Seen, now: Seen) -> Option<&'static str> {
    if now.waiting && !before.waiting {
        return Some(if now.question { "Input needed" } else { "Approval needed" });
    }
    if before.busy && !now.busy {
        if now.error {
            return Some("Reply failed");
        }
        if now.completed_at.is_some() && now.completed_at != before.completed_at {
            return Some("Reply finished");
        }
    }
    None
}

impl ChatHub {
    /// After a pump: compares each changed chat with how it was, and tells.
    pub(super) fn watch(&mut self, update: &Update, cx: &mut Context<Self>) {
        let mut changed: Vec<String> = update
            .changes
            .iter()
            .filter_map(|c| match c {
                ThreadChange::Meta(id) | ThreadChange::Requests(id) | ThreadChange::Timeline(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        changed.dedup();
        for id in changed {
            let Some(state) = self.service.engine().thread(&id) else { continue };
            let record = &state.record;
            // An agent's chat tells through its parent's reply.
            if record.meta.subagent_of.is_some() {
                continue;
            }
            let last = record.turns.last();
            let now = Seen {
                waiting: !state.approvals.is_empty(),
                question: state.approvals.first().is_some_and(|a| a.kind == ApprovalKind::Question),
                busy: record.meta.status.busy(),
                error: record.meta.status == ThreadStatus::Error || last.is_some_and(|t| t.state == TurnState::Failed),
                // A reply you stopped isn't news (T3: `latestRunStopRequested`),
                // nor a compaction the app ran by itself (T3 0345e852e; a failed one still tells).
                completed_at: record.turns.iter().rev().find(|t| !t.kind.is_some_and(TurnKind::is_automatic)).filter(|t| t.state == TurnState::Completed).and_then(|t| t.completed_at),
            };
            let before = self.watch.seen.insert(id.clone(), now);
            let Some(before) = before else { continue };
            let Some(title) = change(before, now) else { continue };
            // A started chat's reply reaches you through its parent's, which it wakes.
            if title == "Reply finished" && record.meta.delegated_from().is_some_and(|d| d.wake) {
                continue;
            }
            let body = record.meta.title.clone();
            self.tell(&id, title, &body, cx);
        }
    }

    fn tell(&mut self, thread: &str, title: &str, body: &str, cx: &mut Context<Self>) {
        if on_screen(thread, cx) {
            return;
        }
        let organize = crate::organize::service::Organize::get(cx);
        let (sink, settings) = {
            let o = organize.read(cx);
            (o.sink.clone(), o.settings.clone())
        };
        if !settings.chat_notify {
            return;
        }
        log::info!("chat: notifying “{title}” for {thread}");
        if settings.system_notifications
            && let Err(error) = sink.notify(&Posted { id: format!("chat:{thread}"), title: title.to_owned(), body: body.to_owned() })
        {
            log::warn!("chat: the notification was refused: {error}");
        }
        if settings.notification_sound {
            sink.chime(settings.notification_volume as f64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Seen, change};

    #[test]
    fn tells_waiting_finishing_and_failing_once() {
        let idle = Seen::default();
        let busy = Seen { busy: true, ..idle };
        assert_eq!(change(busy, Seen { waiting: true, busy: true, ..idle }), Some("Approval needed"));
        assert_eq!(change(busy, Seen { waiting: true, question: true, busy: true, ..idle }), Some("Input needed"));
        assert_eq!(change(busy, Seen { completed_at: Some(5), ..idle }), Some("Reply finished"));
        assert_eq!(change(busy, Seen { error: true, ..idle }), Some("Reply failed"));
        // Stopped (no completion), still waiting, or nothing new: quiet.
        assert_eq!(change(busy, idle), None);
        let waiting = Seen { waiting: true, busy: true, ..idle };
        assert_eq!(change(waiting, waiting), None);
        assert_eq!(change(idle, idle), None);
    }
}
