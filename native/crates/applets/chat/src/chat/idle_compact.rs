//! Idle compaction's clock and setting (docs/native-chat.md, October 28,
//! 2026; T3 Code's `IdleCompactionService` at 125b619, behaviour only).
//!
//! Settings → Chat → "Compact idle chats" (`chatIdleCompaction`): When you
//! return (the default), Before the cache expires, Never. The hub's timer
//! sleeps until the next chat is due (at most [`TICK`]) and passes the
//! setting and the time to `ChatService::idle_sweep`; the rules are the
//! engine's (`chat_model::engine::idle`). Someone who chose "Don't ask
//! again" on the old "Resume with less context" banner (`chat-resume.json`)
//! starts on Never.

use super::ChatHub;
use chat_model::{IdleCompaction, Millis};
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

/// The longest the timer sleeps: a changed setting applies within it.
pub const TICK: Duration = Duration::from_secs(15);

pub fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

/// The old banner's "Don't ask again".
fn declined_before() -> bool {
    let file = super::store_root().join("chat-resume.json");
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .is_some_and(|v| v["never"] == serde_json::Value::Bool(true))
}

/// The setting's value, or the default when it isn't set.
pub fn mode_of(setting: Option<&str>) -> IdleCompaction {
    match setting.and_then(IdleCompaction::from_id) {
        Some(mode) => mode,
        None if declined_before() => IdleCompaction::Off,
        None => IdleCompaction::default(),
    }
}

/// The vault's setting.
pub fn mode(vault: &Path) -> IdleCompaction {
    let setting = chat_store::notes::NoteSettings::read(vault).idle_compaction;
    mode_of(setting.map(IdleCompaction::id))
}

impl ChatHub {
    /// Reads the setting and compacts the chats due as of `now` (the timer
    /// passes the time; checks pass a later one). Returns them.
    pub fn idle_sweep(&mut self, now: Millis, cx: &mut Context<Self>) -> Vec<String> {
        let mode = mode(&self.service.vault().to_owned());
        let (due, update) = self.service.idle_sweep(mode, now);
        for id in &due {
            log::info!("chat {id}: compacting before its prompt cache expires");
        }
        if !update.changes.is_empty() || !update.errors.is_empty() {
            let update = std::rc::Rc::new(update);
            self.watch(&update, cx);
            cx.emit(super::HubUpdate(update));
        }
        due
    }
}

/// The hub's idle-compaction timer.
pub fn start(cx: &mut Context<ChatHub>) -> Task<()> {
    cx.spawn(async move |this: WeakEntity<ChatHub>, cx: &mut AsyncApp| {
        loop {
            let Ok(wait) = this.update(cx, |hub, cx| {
                let now = now_ms();
                hub.idle_sweep(now, cx);
                let next = hub.service.next_idle_compaction(now).map(|at| Duration::from_millis((at - now).max(0) as u64 + 50));
                next.unwrap_or(TICK).min(TICK)
            }) else {
                break;
            };
            cx.background_executor().timer(wait).await;
        }
    })
}
