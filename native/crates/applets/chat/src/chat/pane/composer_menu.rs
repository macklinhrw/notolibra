//! The composer's `/` commands, `$` skills and prompt history (`Composer.tsx`'s
//! commands and skills, `recall`; after T3 Code's composer slash commands,
//! skill picker and composerPromptHistory, upstream ff1db03, MIT). They
//! share the `@` menu's popup and keys (`context`):
//!
//! - `/` as a line's first word lists the built-in commands (at the
//!   prompt's start only: /model, /new, /compact, /usage), then Claude
//!   Code's own commands (its `initialize` list, at the prompt's start;
//!   November 4, 2026, T3 `useComposerMenuItems.ts`), then the provider's
//!   skills unless Settings → Chat turns them off there
//!   (`chatShowSkillsInSlashMenu`); `$` anywhere lists skills. Choosing a
//!   skill or a Claude command writes `$name ` (Claude gets it as
//!   `/name`, `chat_model::skills`). A path (`/tmp/x`) or a price (`$5`)
//!   opens no menu.
//! - ↑ in an empty composer walks back through the prompts you typed in
//!   this chat (not wakes, scheduled runs, resumes or applets' messages:
//!   `chat_model::origin`, T3 `5569a42bf`); ↓ walks forward, then restores
//!   what was being written.

use super::context::{MenuItem, TriggerKind};
use super::*;

/// A built-in command; `unavailable` says why it can't run now.
#[derive(Clone, Debug, PartialEq)]
pub struct SlashCommand {
    pub name: &'static str,
    pub description: String,
    pub icon: &'static str,
    pub unavailable: Option<String>,
}

/// Recalling a sent prompt: which, what it put in the composer, and the
/// draft it replaced.
#[derive(Clone, Debug, Default)]
pub(super) struct Recall {
    index: usize,
    recalled: String,
    draft: String,
}

impl ChatPane {
    fn provider_now(&self, cx: &App) -> ProviderId {
        self.settings(cx).provider()
    }

    /// The built-in commands, with why each can't run now.
    pub(super) fn slash_commands(&self, cx: &App) -> Vec<SlashCommand> {
        let provider = self.provider_now(cx);
        let agent = provider.name();
        let ready = !self.hub.read(cx).service.status(provider).models.is_empty();
        let compact_unavailable = match self.record(cx) {
            Some(r) if r.meta.queued.iter().any(|q| q.compact) => Some("Compaction is queued.".to_owned()),
            Some(r) if !r.messages.is_empty() && r.meta.provider_thread_id.is_some() => None,
            _ => Some("Start a conversation before compacting it.".to_owned()),
        };
        let side = (!self.record(cx).is_some_and(|r| r.turns.iter().any(|t| t.state != TurnState::Running)))
            .then(|| "A side chat starts from a finished reply.".to_owned());
        vec![
            SlashCommand {
                name: "model",
                description: "Choose the model for this chat".into(),
                icon: "cpu",
                unavailable: (!ready).then(|| format!("Models appear once {agent} is ready.")),
            },
            SlashCommand { name: "new", description: "Start a new chat".into(), icon: "message-square-plus", unavailable: None },
            SlashCommand {
                name: "compact",
                description: "Summarize the conversation so far to free context".into(),
                icon: "minimize-2",
                unavailable: compact_unavailable,
            },
            SlashCommand { name: "usage", description: format!("Show your {agent} usage limits"), icon: "gauge", unavailable: None },
            SlashCommand {
                name: "side",
                description: "Ask in a side chat, without adding to this one".into(),
                icon: "messages-square",
                unavailable: side.clone(),
            },
            SlashCommand {
                name: "btw",
                description: "Ask in a side chat, without adding to this one".into(),
                icon: "messages-square",
                unavailable: side,
            },
        ]
        .into_iter()
        // Goals are Codex's (`chat_model::goals`).
        .chain((provider == ProviderId::Codex).then(|| SlashCommand {
            name: "goal",
            description: "Set a goal Codex works toward across turns".into(),
            icon: "target",
            unavailable: None,
        }))
        .collect()
    }

    /// The `/` and `$` menu's rows: commands (opening a prompt only), then skills.
    pub(super) fn slash_items(&self, kind: TriggerKind, from: usize, query: &str, cx: &App) -> Vec<MenuItem> {
        let status = self.hub.read(cx).service.status(self.provider_now(cx));
        let skills = &status.skills;
        let found = chat_model::skills::search_skills(skills, query).into_iter().take(40).cloned().map(MenuItem::Skill);
        let with_skills = crate::appearance::settings(cx).chat_slash_skills;
        match kind {
            TriggerKind::Command => {
                let builtins = if from == 0 { self.slash_commands(cx) } else { Vec::new() };
                let lowered = query.to_lowercase();
                // The provider's own commands at the prompt's start: not the
                // ones built in here (ours run /compact), nor skills listed below.
                let own: Vec<ChatSkill> = if from == 0 {
                    let taken = |name: &str| builtins.iter().any(|b| b.name == name) || skills.iter().any(|s| s.name == name);
                    let commands: Vec<ChatSkill> = status.commands.iter().filter(|c| !taken(&c.name)).cloned().collect();
                    chat_model::skills::search_skills(&commands, query).into_iter().take(40).cloned().collect()
                } else {
                    Vec::new()
                };
                let builtins = builtins.into_iter().filter(|c| c.name.starts_with(&lowered)).map(MenuItem::Command);
                let own = own.into_iter().map(MenuItem::Skill);
                if with_skills { builtins.chain(own).chain(found).collect() } else { builtins.chain(own).collect() }
            }
            _ => found.collect(),
        }
    }

    /// The built-in commands: the model picker, a new chat, compaction and usage limits.
    pub fn run_command(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match name {
            "model" => self.toggle_picker(window, cx),
            "new" => self.new_chat(window, cx),
            // The question follows (`side_chats`).
            "side" | "btw" => self.composer.update(cx, |editor, cx| editor.replace_range(0, 0, &format!("/{name} "), cx)),
            "compact" => self.compact(cx),
            // `/goal ` stays in the composer for its objective (or clear, pause, resume).
            "goal" => {
                let length = self.composer.read(cx).text().len();
                self.composer.update(cx, |editor, cx| editor.replace_range(0, length, "/goal ", cx));
            }
            "usage" => {
                let provider = self.provider_now(cx);
                self.hub.update(cx, |hub, cx| {
                    hub.service.ask_limits(provider);
                    cx.notify();
                });
            }
            _ => {}
        }
    }

    /// The prompts you typed in this chat, oldest first, repeats folded.
    pub fn prompt_history(&self, cx: &App) -> Vec<String> {
        let mut entries: Vec<String> = Vec::new();
        for message in self.record(cx).map(|r| r.messages.as_slice()).unwrap_or(&[]) {
            if message.role == Role::User
                && message.typed_by_user()
                && !message.text.trim().is_empty()
                && entries.last() != Some(&message.text)
            {
                entries.push(message.text.clone());
            }
        }
        entries
    }

    /// ↑ (`direction` −1) in an empty composer recalls the latest prompt, then
    /// older ones; ↓ walks forward, then restores the draft. `false` leaves
    /// the key to the editor.
    pub(super) fn recall(&mut self, direction: isize, cx: &mut Context<Self>) -> bool {
        let entries = self.prompt_history(cx);
        let value = self.composer.read(cx).text().to_owned();
        if self.recall.as_ref().is_some_and(|r| r.recalled != value) {
            self.recall = None;
        }
        let recall = match self.recall.clone() {
            Some(recall) => recall,
            None if direction < 0 && value.trim().is_empty() && !entries.is_empty() => {
                Recall { index: entries.len(), recalled: value.clone(), draft: value.clone() }
            }
            None => return false,
        };
        let Some(index) = recall.index.checked_add_signed(direction) else { return true };
        let next = entries.get(index).cloned();
        let text = next.clone().unwrap_or_else(|| recall.draft.clone());
        self.recall = next.map(|_| Recall { index, recalled: text.clone(), draft: recall.draft });
        let length = value.len();
        self.composer.update(cx, |editor, cx| editor.replace_range(0, length, &text, cx));
        true
    }
}
