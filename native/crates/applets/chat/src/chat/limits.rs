//! Usage-limit recovery's clock (T3 Code's `UsageLimitRecoveryWorker`, at
//! `125b619`, behaviour only): the hub looks for chats whose limit has
//! reset and that wait for it (Resume at reset, or snoozed) when it starts
//! and then at least every 5 seconds, sooner when a reset is due, and hands
//! them `LimitReset` (`ChatService::limit_sweep`). A schedule is stored with
//! its chat, so it survives quitting: when a workspace opens, the vault's
//! stored chats are read off the UI thread and, if any waits on a reset,
//! the hub starts at once (and so fires a reset that passed while the app
//! was closed) even with no chat pane open.

use super::{ChatHub, HubUpdate};
use chat_model::Millis;
use gpui_kit::*;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// The longest the clock sleeps.
const TICK: Millis = 5_000;

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

impl ChatHub {
    /// A chat newly stopped at a usage limit takes Settings → Chat's
    /// defaults: resume at reset, snooze until then (T3's
    /// `autoResumeLimitedThreads`, `snoozeLimitedThreads`). Once per stop,
    /// so cancelling it from the banner sticks.
    pub fn apply_limit_defaults(&mut self, update: &chat_runtime::Update, cx: &mut Context<Self>) {
        let settings = crate::appearance::settings(cx);
        let (resume, snooze) = (settings.chat_resume_limited, settings.chat_snooze_limited);
        if !resume && !snooze {
            return;
        }
        let threads: Vec<String> = update
            .changes
            .iter()
            .filter_map(|c| if let chat_model::ThreadChange::Meta(id) = c { Some(id.clone()) } else { None })
            .collect();
        for thread in threads {
            let Some(stop) = self.service.engine().limit_stop(&thread) else { continue };
            if !stop.schedulable() || stop.resume || stop.snooze || !self.limit_defaults.insert((thread.clone(), stop.at)) {
                continue;
            }
            let command = chat_model::Command::LimitRecovery { thread, resume: resume.then_some(true), snooze: snooze.then_some(true) };
            let update = self.service.command(command);
            cx.emit(HubUpdate(Rc::new(update)));
        }
    }

    /// Hands every chat whose reset has passed its `LimitReset`; returns when
    /// the next waits.
    pub fn sweep_limits(&mut self, now: Millis, cx: &mut Context<Self>) -> Option<Millis> {
        // Scheduled runs share this clock (`sweep_schedules`).
        let schedules = self.sweep_schedules(now, cx);
        let (due, update) = self.service.limit_sweep(now);
        if !due.is_empty() {
            log::info!("chat: usage limits reset for {} chat(s): {}", due.len(), due.join(", "));
            cx.emit(HubUpdate(Rc::new(update)));
        }
        [self.service.next_limit_reset(), schedules].into_iter().flatten().min()
    }

    /// Runs the schedules due at `now` (docs/native-chat.md, scheduled
    /// runs; `ChatService::schedule_sweep`); returns when the next is due.
    pub fn sweep_schedules(&mut self, now: Millis, cx: &mut Context<Self>) -> Option<Millis> {
        let (ran, update) = self.service.schedule_sweep(now);
        if !ran.is_empty() || !update.changes.is_empty() {
            log::info!("chat: scheduled runs: {}", ran.join(", "));
            let update = Rc::new(update);
            self.watch(&update, cx);
            cx.emit(HubUpdate(update));
        }
        self.service.next_schedule_due()
    }
}

/// The hub's clock.
pub fn start(cx: &mut Context<ChatHub>) -> Task<()> {
    cx.spawn(async move |this: WeakEntity<ChatHub>, cx: &mut AsyncApp| {
        loop {
            let Ok(next) = this.update(cx, |hub, cx| hub.sweep_limits(now_ms(), cx)) else { break };
            let wait = next.map(|at| (at - now_ms() + 50).clamp(250, TICK)).unwrap_or(TICK);
            cx.background_executor().timer(Duration::from_millis(wait as u64)).await;
        }
    })
}

/// At a workspace's start: if a stored chat waits on a limit's reset, the
/// vault's hub starts now.
pub fn wake_scheduled(vault: &Path, cx: &mut App) {
    let (root, name, vault) = (super::store_root(), vault.to_string_lossy().trim_end_matches('/').to_owned(), vault.to_owned());
    let task = cx.background_executor().spawn(async move {
        let store = chat_store::ThreadStore::open(&root, &name).ok()?;
        // …or a schedule is on: runs fire only while the app is open.
        let waiting = store.indexed().iter().any(|s| s.usage_limit.as_ref().is_some_and(|l| l.resume || l.snooze));
        (waiting || store.schedules().iter().any(|s| s.enabled)).then_some(())
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        if task.await.is_some() {
            let _ = cx.update(|cx| super::hub(&vault, cx));
        }
    })
    .detach();
}
