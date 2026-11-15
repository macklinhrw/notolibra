//! Scheduled chat runs in the service (`chat_model::schedules`; T3 Code's
//! `ScheduledTaskService` at 125b619, behaviour only). The app's clock
//! (`app/src/chat/limits.rs`, the usage-limit timer) calls
//! [`ChatService::schedule_sweep`] with the time and sleeps until
//! [`ChatService::next_schedule_due`]; checks pass later times instead.
//!
//! - A due run whose kind is a time of day and that is more than 10 minutes
//!   late (the app was closed) is skipped to its next time; an interval run
//!   runs once, however late (T3's catch-up).
//! - A run whose provider is at its usage limit (the account's live limits,
//!   or the bound chat's own stop) waits for the reset.
//! - A new-chat run creates a chat with the schedule's settings, marked as
//!   scheduled, titled by the schedule, and sends the prompt; a run into a
//!   chat queues the prompt behind its reply (loading it first). The message
//!   id is `schedule:<id>:<due time>`, so a run is never sent twice.
//! - The next run counts from the run (T3: from when it completed).

use super::*;
use chat_model::delegation::ScheduledBy;
use chat_model::schedules::{self, RunStatus, Schedule, ScheduleTarget};

/// T3's prompt cap.
pub const MAX_PROMPT: usize = 120_000;

impl ChatService {
    fn schedule_list(&mut self) -> &mut Vec<Schedule> {
        if self.extras.schedules.is_none() {
            self.extras.schedules = Some(self.store.schedules());
        }
        self.extras.schedules.as_mut().unwrap()
    }

    fn save_schedule_list(&mut self) {
        let list = self.schedule_list().clone();
        if let Err(error) = self.store.save_schedules(&list) {
            log::error!("chat: could not save the schedules: {error}");
        }
    }

    /// Every schedule, in the order made.
    pub fn schedules(&mut self) -> Vec<Schedule> {
        self.schedule_list().clone()
    }

    pub fn schedule(&mut self, id: &str) -> Option<Schedule> {
        self.schedule_list().iter().find(|s| s.id == id).cloned()
    }

    /// Adds or replaces a schedule. Its next run is counted from now when
    /// it is new, turned on or its times changed; edits to its title, prompt
    /// or settings keep it (T3).
    pub fn save_schedule(&mut self, mut schedule: Schedule, now: Millis) -> Result<Schedule, String> {
        schedule.kind.check()?;
        schedule.title = schedule.title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
        if schedule.prompt.trim().is_empty() {
            return Err("A schedule needs a prompt.".into());
        }
        if schedule.prompt.chars().count() > MAX_PROMPT {
            return Err(format!("The prompt is longer than {MAX_PROMPT} characters."));
        }
        if schedule.title.is_empty() {
            schedule.title = schedule.prompt.lines().next().unwrap_or("").trim().chars().take(80).collect();
        }
        let existing = self.schedule(&schedule.id);
        schedule.next_run_at = match &existing {
            Some(old) if old.enabled && schedule.enabled && old.kind.same_times(&schedule.kind) => old.next_run_at,
            _ => schedule.next_after(now),
        };
        if let Some(old) = &existing {
            schedule.created_at = old.created_at;
            schedule.created_by = old.created_by.clone();
            schedule.last_run_at = old.last_run_at;
            schedule.last_run_status = old.last_run_status;
            schedule.last_run_error = old.last_run_error.clone();
            schedule.last_chat = old.last_chat.clone();
            schedule.run_count = old.run_count;
        }
        schedule.updated_at = now;
        let list = self.schedule_list();
        match list.iter_mut().find(|s| s.id == schedule.id) {
            Some(slot) => *slot = schedule.clone(),
            None => list.push(schedule.clone()),
        }
        self.save_schedule_list();
        Ok(schedule)
    }

    pub fn delete_schedule(&mut self, id: &str) -> bool {
        let list = self.schedule_list();
        let before = list.len();
        list.retain(|s| s.id != id);
        let gone = list.len() != before;
        if gone {
            self.save_schedule_list();
        }
        gone
    }

    /// When the next run is due, if any.
    pub fn next_schedule_due(&mut self) -> Option<Millis> {
        self.schedule_list().iter().filter(|s| s.enabled).filter_map(|s| s.next_run_at).min()
    }

    /// Runs every schedule due at `now` (late times of day skipped); returns
    /// the ones that ran.
    pub fn schedule_sweep(&mut self, now: Millis) -> (Vec<String>, Update) {
        let due: Vec<Schedule> = self.schedule_list().iter().filter(|s| s.due(now)).cloned().collect();
        let mut update = Update::default();
        let mut ran = Vec::new();
        for schedule in due {
            let at = schedule.next_run_at.unwrap_or(now);
            if schedule.last_run_status != RunStatus::Deferred && schedules::missed(&schedule.kind, at, now) {
                log::info!("chat: schedule “{}” missed its {} run while the app was closed", schedule.title, schedules::when(at, now));
                self.update_schedule(&schedule.id, |s| {
                    s.next_run_at = s.next_after(now);
                    s.last_run_status = RunStatus::Missed;
                    s.last_run_error = None;
                });
                continue;
            }
            match self.run_schedule(&schedule.id, now, false) {
                Ok((chat, next)) => {
                    update.changes.extend(next.changes);
                    update.errors.extend(next.errors);
                    if chat.is_some() {
                        ran.push(schedule.id.clone());
                    }
                }
                Err(error) => log::warn!("chat: schedule “{}” failed: {error}", schedule.title),
            }
        }
        (ran, update)
    }

    fn update_schedule(&mut self, id: &str, change: impl FnOnce(&mut Schedule)) {
        if let Some(schedule) = self.schedule_list().iter_mut().find(|s| s.id == id) {
            change(schedule);
            self.save_schedule_list();
        }
    }

    /// Runs a schedule now (due, or Run now): the chat it went to, or
    /// `None` when it waits for a usage limit.
    pub fn run_schedule(&mut self, id: &str, now: Millis, manual: bool) -> Result<(Option<ThreadId>, Update), String> {
        let Some(schedule) = self.schedule(id) else { return Err("That schedule no longer exists.".into()) };
        let bound = schedule.bound_chat().map(str::to_owned);
        let summary = bound.as_ref().and_then(|chat| self.summaries().into_iter().find(|s| s.id == *chat));
        if let Some(chat) = &bound
            && summary.is_none()
        {
            let error = "Its chat no longer exists.".to_owned();
            self.update_schedule(id, |s| {
                s.last_run_status = RunStatus::Failed;
                s.last_run_error = Some(error.clone());
                s.last_run_at = Some(now);
                s.next_run_at = s.next_after(now);
            });
            let _ = chat;
            return Err(error);
        }
        let provider = summary.as_ref().map(|s| s.provider).unwrap_or_else(|| schedule.settings.provider());
        // A provider at its limit (or the chat's own stop) waits for the reset.
        let chat_stop = summary
            .as_ref()
            .and_then(|s| s.usage_limit.as_ref())
            .filter(|stop| stop.schedulable())
            .and_then(|stop| stop.resets_at)
            .filter(|at| *at > now);
        if let Some(until) = schedules::limited_until(self.engine.limits(provider), now).or(chat_stop) {
            let message =
                format!("{} is at its usage limit; the run waits for its reset at {}.", provider.name(), schedules::when(until, now));
            log::info!("chat: schedule “{}”: {message}", schedule.title);
            self.update_schedule(id, |s| {
                s.next_run_at = Some(until);
                s.last_run_status = RunStatus::Deferred;
                s.last_run_error = Some(message.clone());
            });
            return if manual { Err(message) } else { Ok((None, Update::default())) };
        }
        let key = format!("schedule:{}:{}", schedule.id, if manual { now } else { schedule.next_run_at.unwrap_or(now) });
        let mark = Some(Some(ScheduledBy { id: schedule.id.clone(), title: schedule.title.clone() }));
        let mut update = Update::default();
        let merge = |next: Update, update: &mut Update| {
            update.changes.extend(next.changes);
            update.errors.extend(next.errors);
        };
        let chat = match &schedule.target {
            ScheduleTarget::NewChat => {
                let chat = uuid::Uuid::new_v4().to_string();
                let s = &schedule.settings;
                let patch = SettingsPatch {
                    provider: Some(s.provider()),
                    mode: Some(s.mode),
                    model: Some(s.model.clone()),
                    effort: Some(s.effort.clone()),
                    fast: Some(s.fast),
                    context_window: Some(s.context_window),
                    thinking: Some(s.thinking),
                };
                merge(self.command(Command::Create { id: chat.clone(), settings: patch }), &mut update);
                merge(self.command(Command::SetOrigin { thread: chat.clone(), delegated: None, scheduled: mark }), &mut update);
                merge(
                    self.command(Command::Send {
                        thread: chat.clone(),
                        client_id: key,
                        text: schedule.prompt.clone(),
                        context: Vec::new(),
                        workspace: None,
                    }),
                    &mut update,
                );
                merge(self.command(Command::Rename { thread: chat.clone(), title: schedule.title.clone() }), &mut update);
                chat
            }
            ScheduleTarget::Chat { id: chat } => {
                // T3's queue: behind the reply under way, else at once; the chat's own model.
                let item = QueuedMessage {
                    id: key,
                    text: schedule.prompt.clone(),
                    context: Vec::new(),
                    workspace: None,
                    images: Vec::new(),
                    files: Vec::new(),
                    compact: false,
                };
                merge(
                    self.command_loaded(chat, Command::SetOrigin { thread: chat.clone(), delegated: None, scheduled: mark }),
                    &mut update,
                );
                merge(self.command_loaded(chat, Command::Queue { thread: chat.clone(), item }), &mut update);
                chat.clone()
            }
        };
        let error = update.errors.last().cloned();
        self.update_schedule(id, |s| {
            s.last_run_at = Some(now);
            s.last_run_status = if error.is_some() { RunStatus::Failed } else { RunStatus::Succeeded };
            s.last_run_error = error.clone();
            s.last_chat = Some(chat.clone());
            s.run_count += 1;
            s.next_run_at = s.next_after(now);
        });
        log::info!("chat: schedule “{}” ran in {chat}", schedule.title);
        Ok((Some(chat), update))
    }
}
