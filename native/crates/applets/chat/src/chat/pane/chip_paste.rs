//! Chips survive copy and paste (T3 Code `composerInlineTokenPaste.ts`,
//! `dcf051e86`): a chip's record (what it points to and what was captured)
//! lives with the composer that made it, so text copied from one chat's
//! composer and pasted into another's had chips with nothing behind them.
//! Every composer now also keeps its chips' records in one app-wide table,
//! and a pasted chip finds its record there. A pasted chat link (Copy link's
//! `[Title](brain-chat:…)`, or the bare `brain-chat:…`) becomes a chat chip
//! (T3's `MarkdownThreadLink`).

use super::*;
use std::sync::{LazyLock, Mutex};

/// Chips' records by id, from every composer this session.
static RECORDS: LazyLock<Mutex<HashMap<String, ContextRecord>>> = LazyLock::new(Default::default);

/// Keeps `records` for pastes elsewhere.
pub fn remember(records: &[ContextRecord]) {
    let mut all = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    for record in records {
        all.insert(record.id.clone(), record.clone());
    }
}

/// A chip's record kept by any composer.
pub fn recall(id: &str) -> Option<ContextRecord> {
    RECORDS.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
}

/// A pasted chat link: the chat and its label, when the paste is only that.
pub fn pasted_chat(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let (label, href) = match text.strip_prefix('[').and_then(|rest| rest.split_once("](")) {
        Some((label, rest)) => (label.to_owned(), rest.strip_suffix(')')?.to_owned()),
        None => (String::new(), text.to_owned()),
    };
    match chat_model::links::parse(&href)? {
        chat_model::links::ChatLink::Chat { thread } => Some((thread, label)),
        _ => None,
    }
}

impl ChatPane {
    /// The composer's bounds as last drawn (for the checks' drags).
    pub fn composer_bounds_for_test(&self) -> Option<Bounds<Pixels>> {
        Some(self.composer_bounds.get()).filter(|b| b.size.width > px(0.))
    }

    /// The composer's chips and whether each has its record here (for the checks).
    pub fn composer_chips_for_test(&self, cx: &App) -> Vec<(String, String, bool)> {
        let text = self.composer.read(cx).text();
        let have = self.records_for(text);
        chat_model::context::context_references(text)
            .into_iter()
            .map(|r| (r.kind.clone(), r.id.clone(), have.iter().any(|h| h.id == r.id)))
            .collect()
    }

    /// After a paste: chips in the composer with no record here take theirs
    /// from the app-wide table.
    pub(super) fn adopt_pasted_chips(&mut self, cx: &App) {
        let text = self.composer.read(cx).text();
        if !text.contains("brain-context://") {
            return;
        }
        let missing: Vec<ContextRecord> = {
            let have = self.records_for(text);
            chat_model::context::context_references(text)
                .iter()
                .filter(|r| !have.iter().any(|h| h.id == r.id))
                .filter_map(|r| recall(&r.id))
                .collect()
        };
        if !missing.is_empty() {
            self.add_records(missing);
        }
    }

    /// ⌘V of a chat link alone: a chat chip instead. `false` leaves the paste.
    pub(super) fn paste_chat_link(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((thread, label)) = pasted_chat(text) else { return false };
        let title = self
            .hub
            .read(cx)
            .service
            .summaries()
            .into_iter()
            .find(|s| s.id == thread)
            .map(|s| s.title)
            .filter(|t| !t.is_empty())
            .unwrap_or(if label.is_empty() { "Chat".into() } else { label });
        let record = self.chat_record(&thread, &title, cx);
        self.insert_records(vec![record], window, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::pasted_chat;

    #[test]
    fn reads_pasted_chat_links() {
        assert_eq!(pasted_chat("[Garden plans](brain-chat:abc-1)"), Some(("abc-1".into(), "Garden plans".into())));
        assert_eq!(pasted_chat(" brain-chat:abc-1 "), Some(("abc-1".into(), String::new())));
        assert_eq!(pasted_chat("see [x](brain-chat:abc-1) here"), None);
        assert_eq!(pasted_chat("[Reply](brain-chat-message:abc-1/m1)"), None);
    }
}
