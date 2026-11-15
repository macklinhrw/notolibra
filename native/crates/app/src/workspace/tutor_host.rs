//! The Tutor applet in the workspace (`crate::learn::tutor_pane`): the
//! `tutor` pane kind, opened beside Learn as a chat opens beside the
//! documents (`tools_host`), its lesson and chat saved with the layout
//! (`lesson`, `threadId`), and Add to Tutor from Learn and from explainers
//! in the app's browser.

use super::{PaneContent, PaneWorkspace};
use crate::learn::{TutorEvent, TutorPane};
use chat_model::ContextRecord;
use gpui_kit::*;
use serde_json::{Map, Value};

impl PaneWorkspace {
    /// A Tutor pane's view, from its descriptor.
    pub(super) fn mount_tutor(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (PaneContent, Vec<Subscription>) {
        let state = self.layout.panels.get(id).map(|p| p.state.clone()).unwrap_or_default();
        let workspace = super::chat_workspace(cx.entity().downgrade());
        let view = cx.new(|cx| TutorPane::new(Some(workspace), &state, window, cx));
        let pane = id.to_owned();
        let subscription =
            cx.subscribe_in(&view, window, move |this, _, event: &TutorEvent, window, cx| this.tutor_event(&pane, event, window, cx));
        (PaneContent::Tutor(view), vec![subscription])
    }

    /// Whether pane `id` is on screen: its group's active tab, in a group shown (verification runs).
    pub fn visible_for_test(&self, id: &str) -> bool {
        self.layout.visible_groups().iter().any(|g| g.active_view.as_deref() == Some(id))
    }

    pub fn tutor_view(&self, id: &str) -> Option<Entity<TutorPane>> {
        match self.contents.get(id) {
            Some(PaneContent::Tutor(view)) => Some(view.clone()),
            _ => None,
        }
    }

    /// `openTool`'s state for a Tutor pane already open: its lesson and chat.
    pub(super) fn patch_tutor(&mut self, id: &str, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.tutor_view(id) else { return };
        let Some(lesson) = state.get("lesson").and_then(Value::as_str).map(str::to_owned) else { return };
        let chat = state.get("threadId").and_then(Value::as_str).map(str::to_owned);
        view.update(cx, |view, cx| view.set_lesson(&lesson, chat, window, cx));
    }

    /// Brings up a Tutor pane on `lesson` (its chat `chat`, else the one used
    /// last), beside `from`: the open one, else a new one. `records` (Add to
    /// Tutor) go into its composer as chips, focused: the chat shown if a
    /// Tutor pane on the lesson was on screen, else a new chat. Returns the pane's id.
    pub fn open_tutor(
        &mut self,
        lesson: &str,
        chat: Option<String>,
        records: Vec<ContextRecord>,
        from: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let mut state = Map::new();
        state.insert("lesson".into(), Value::String(lesson.to_owned()));
        if let Some(chat) = &chat {
            state.insert("threadId".into(), Value::String(chat.clone()));
        }
        // Never in place of a launcher tab: Add to Tutor comes from a page that stays.
        let from = from.filter(|f| self.pane(f).is_some_and(|p| p.kind != "launcher"));
        // A Tutor pane on screen on this lesson keeps its chat for Add to Tutor
        // (Macklin, November 1, 2026: "only make the new chat when the tutor
        // window is not visible already, if it is then add to current chat").
        let shown = (!records.is_empty())
            .then(|| self.shown_panes().into_iter().find(|id| self.tutor_view(id).is_some_and(|v| v.read(cx).lesson() == Some(lesson))))
            .flatten();
        let on_screen = shown.is_some();
        let id = match shown {
            Some(id) => id,
            None => self.open_tool("tutor", state, from, window, cx)?,
        };
        let view = self.tutor_view(&id)?;
        // Add to Tutor: its chips go to the chat shown if the pane was on screen,
        // else to a new chat. Otherwise a pane just opened was made on its saved
        // state, and one already open moves to the lesson.
        view.update(cx, |view, cx| {
            if !records.is_empty() && !on_screen {
                view.add_in_new_chat(lesson, records, window, cx);
            } else {
                if view.lesson() != Some(lesson) || chat.is_some() {
                    view.set_lesson(lesson, chat, window, cx);
                }
                if !records.is_empty() {
                    view.insert_records(records, window, cx);
                }
            }
        });
        self.activate(&id, true, window, cx);
        self.focus_pane(&id, window, cx);
        Some(id)
    }

    fn tutor_event(&mut self, pane: &str, event: &TutorEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TutorEvent::State(patch) => {
                if let Some(descriptor) = self.layout.panels.get_mut(pane) {
                    for (key, value) in patch {
                        if value.is_null() {
                            descriptor.state.remove(key);
                        } else {
                            descriptor.state.insert(key.clone(), value.clone());
                        }
                    }
                    self.persist();
                }
            }
            // Links, notes and reveals, as the Chat applet's (links to atoms open in Learn).
            TutorEvent::Chat(event) => self.chat_event(pane, event, window, cx),
            TutorEvent::OpenLesson(lesson) => {
                if let Some(id) = self.open_tool("learn", Map::new(), Some(pane), window, cx)
                    && let Some(view) = self.learn_view(&id)
                {
                    view.update(cx, |learn, cx| learn.show_lesson(lesson, cx));
                }
            }
        }
    }
}
