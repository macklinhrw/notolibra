//! Side chats (T3 Code `50c1c5dc5`, `docs/user/thread-sidebar.md` "Side
//! chats"): a message starting `/side` or `/btw` asks its question in a new
//! chat that starts with what this one knows (a fork from its last finished
//! reply), without adding to it; this chat can keep working meanwhile. The
//! side chat opens in the pane with a banner naming its chat and Bring back,
//! which returns there with the side chat as a chip in the composer, so the
//! next message carries it. Side chats don't show in the chat list; the
//! details card lists them, and deleting a chat deletes its side chats.
//!
//! Which chats are side chats is the app's (`<chat store>/chat-side.json`,
//! side chat → its chat), not the engine's: a side chat is a fork.

use super::*;
use std::collections::BTreeMap;

fn file() -> PathBuf {
    super::super::store_root().join("chat-side.json")
}

static CACHE: std::sync::Mutex<Option<BTreeMap<String, String>>> = std::sync::Mutex::new(None);

/// Side chat → the chat it was asked from (read once, then kept).
pub fn side_chats() -> BTreeMap<String, String> {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.get_or_insert_with(|| std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()).clone()
}

fn write(all: &BTreeMap<String, String>) {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(all.clone());
    let file = file();
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(file, serde_json::to_vec_pretty(all).unwrap_or_default());
}

/// `/side question` or `/btw question`: the question.
pub fn side_question(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/side").or_else(|| text.trim_start().strip_prefix("/btw"))?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

impl ChatPane {
    /// The chat this one is a side chat of.
    pub fn side_parent(&self) -> Option<String> {
        side_chats().get(self.thread.as_ref()?).cloned()
    }

    /// Asks `question` in a new side chat of the chat shown, and shows it.
    pub(super) fn start_side_chat(&mut self, question: &str, window: &mut Window, cx: &mut Context<Self>) {
        if question.is_empty() {
            self.error = Some("Write your question after /side.".into());
            return cx.notify();
        }
        let Some(record) = self.record(cx).cloned() else { return };
        // From its last finished reply.
        let finished: Vec<&ChatTurn> = record.turns.iter().filter(|t| t.state != TurnState::Running).collect();
        let Some(message) = finished
            .iter()
            .rev()
            .find_map(|t| record.messages.iter().rev().find(|m| m.turn_id.as_deref() == Some(t.id.as_str())).map(|m| m.id.clone()))
        else {
            self.error = Some("A side chat starts from a finished reply: wait for the first one.".into());
            return cx.notify();
        };
        let (parent, id) = (record.meta.id.clone(), uuid::Uuid::new_v4().to_string());
        let update = self.hub.update(cx, |hub, cx| hub.command(Command::Fork { thread: parent.clone(), message, id: id.clone() }, cx));
        if let Some(error) = update.errors.last() {
            self.error = Some(error.clone());
            return cx.notify();
        }
        let mut all = side_chats();
        all.insert(id.clone(), parent);
        write(&all);
        let title: String = format!("Side: {question}").chars().take(80).collect();
        self.hub.update(cx, |hub, cx| hub.command(Command::Rename { thread: id.clone(), title }, cx));
        self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        self.draft_changed(cx);
        self.open_thread(Some(id.clone()), cx);
        let command = Command::Send {
            thread: id,
            client_id: uuid::Uuid::new_v4().to_string(),
            text: question.to_owned(),
            context: Vec::new(),
            workspace: None,
        };
        let update = self.hub.update(cx, |hub, cx| hub.command(command, cx));
        self.error = update.errors.last().cloned();
        self.focus(window, cx);
        cx.notify();
    }

    /// Bring back: the chat it was asked from, with this side chat as a
    /// chip in its composer.
    pub fn bring_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(parent), Some(side)) = (self.side_parent(), self.thread.clone()) else { return };
        let title = self.record(cx).map(|r| r.meta.title.clone()).unwrap_or_default();
        self.open_thread(Some(parent), cx);
        let record = self.chat_record(&side, &title, cx);
        self.insert_records(vec![record], window, cx);
    }

    /// A deleted chat's side chats go with it; a deleted side chat leaves the map.
    pub(super) fn forget_side_chats(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut all = side_chats();
        let sides: Vec<String> = all.iter().filter(|(_, parent)| *parent == id).map(|(side, _)| side.clone()).collect();
        let changed = all.remove(id).is_some() || !sides.is_empty();
        for side in &sides {
            all.remove(side);
        }
        if changed {
            write(&all);
        }
        for side in sides {
            self.list_command(&side.clone(), Command::Delete { thread: side }, cx);
        }
    }

    /// The side chat's banner: which chat it belongs to, and Bring back.
    pub(super) fn render_side_banner(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> Option<::ui::Banner> {
        let parent = self.side_parent()?;
        let title = self
            .hub
            .read(cx)
            .service
            .summaries()
            .into_iter()
            .find(|s| s.id == parent)
            .map(|s| s.title)
            .unwrap_or_else(|| "its chat".into());
        let busy = self.record(cx).is_some_and(|r| r.meta.status.busy());
        let content = div()
            .py(px(3.))
            .min_w_0()
            .text_color(pal.foreground)
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(format!("Side chat of “{title}”"));
        Some(
            ::ui::Banner::new("chat-side")
                .icon(::ui::Icon::new("messages-square").size_px(px(12.)).color(pal.muted_foreground))
                .content(content)
                .action(
                    ::ui::Button::new("chat-side-open")
                        .label("Open chat")
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_thread(Some(parent.clone()), cx))),
                )
                .action(
                    ::ui::Button::new("chat-side-bring-back")
                        .label("Bring back")
                        .xsmall()
                        .outline()
                        .disabled(busy)
                        .tooltip("Back to its chat, with this side chat in your next message")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.bring_back(window, cx))),
                ),
        )
    }

    /// The details card's Side chats: this chat's, by title.
    pub(super) fn side_chats_of_shown(&self, cx: &App) -> Vec<(String, String)> {
        let Some(id) = self.thread.as_ref() else { return Vec::new() };
        let summaries = self.hub.read(cx).service.summaries();
        side_chats()
            .into_iter()
            .filter(|(_, parent)| parent == id)
            .map(|(side, _)| {
                let title = summaries.iter().find(|s| s.id == side).map(|s| s.title.clone()).unwrap_or_else(|| "Side chat".into());
                (side, title)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::side_question;

    #[test]
    fn reads_side_questions() {
        assert_eq!(side_question("/side what is a mulch?"), Some("what is a mulch?"));
        assert_eq!(side_question("/btw  why"), Some("why"));
        assert_eq!(side_question("/side"), Some(""));
        assert_eq!(side_question("/sidewalk"), None);
        assert_eq!(side_question("ask /side"), None);
    }
}
