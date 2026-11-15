//! `@` a chat (T3 Code's thread mentions in the composer menu, `4ab7084aa`,
//! behaviour only): typing after `@` lists the chats whose titles match,
//! after the vault's files; choosing one puts a chat chip in the prompt.
//! The chip carries the chat's conversation note, read from memory or, for
//! a chat not loaded, from the store off the UI thread.

use super::context::MenuItem;
use super::*;

/// Chats `@` lists at most.
const CHAT_LIMIT: usize = 6;

impl ChatPane {
    /// The chats matching `query` (none before something is typed), newest first.
    pub(super) fn mention_chats(&self, query: &str, cx: &App) -> Vec<MenuItem> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let all_chats = "chats".starts_with(&query) || "chat".starts_with(&query);
        let summaries = self.hub.read(cx).service.summaries();
        summaries
            .into_iter()
            .filter(|s| s.parent.is_none() && self.thread.as_deref() != Some(s.id.as_str()))
            .filter(|s| all_chats || s.title.to_lowercase().contains(&query))
            .take(CHAT_LIMIT)
            .map(|s| {
                let when = chat_model::lifecycle::short_time(s.last_activity_at, now_ms());
                let detail = if s.preview.is_empty() { format!("Chat · {when}") } else { format!("Chat · {when} · {}", s.preview) };
                MenuItem::Chat { thread: s.id, title: s.title, detail }
            })
            .collect()
    }

    /// The chip's record: from memory, else its note filled in from the store.
    pub(super) fn chat_record(&mut self, thread: &str, title: &str, cx: &mut Context<Self>) -> ContextRecord {
        let loaded = self.hub.read(cx).service.engine().thread(thread).map(|t| t.record.meta.note.as_ref().map(|n| n.path.clone()));
        let record = crate::chat::links::chat_mention(thread, title, loaded.clone().flatten().as_deref());
        if loaded.is_none() {
            let (root, vault, thread, mut later) = (
                crate::chat::store_root(),
                self.vault.to_string_lossy().trim_end_matches('/').to_owned(),
                thread.to_owned(),
                record.clone(),
            );
            let task = cx
                .background_executor()
                .spawn(async move { chat_store::ThreadStore::open(&root, &vault).ok()?.read(&thread).ok()?.meta.note.map(|n| n.path) });
            cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                let Some(note) = task.await else { return };
                later.fields.insert("note".into(), note.into());
                let _ = this.update(cx, |this, _| this.add_records(vec![later]));
            })
            .detach();
        }
        record
    }
}
