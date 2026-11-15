//! The Tutor applet (docs/learn.md → The Tutor applet): a lesson's chats
//! with the learner in a pane of their own, beside what they're reading.
//!
//! It is the Chat applet's own pane (`ChatPane::new_in`, embedded) on
//! Learn's chat store, so the conversation, its header and the composer are
//! the same as everywhere. The lesson is its project, as in T3 Code: a
//! lesson picker at the top, and the chat list narrowed to that lesson's
//! chats (`ChatPane::set_scope`: the tutor, its forks and side chats).
//! New chat starts another chat with the lesson's tutor and records it in
//! the lesson's `chats`. The pane keeps its lesson and chat in its saved
//! state (`lesson`, `threadId`), so it comes back after a restart or after
//! its tab is unloaded. Each message carries where the learner is
//! (`agents::lesson_context`). Add to Tutor lands here (`insert_records`).

use super::agents;
use crate::chat::{ChatEvent, ChatPane, Space};
use chat_model::ContextRecord;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use learn::library::Library;
use learn::schedule::Scheduler;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use ui::StyledExt as _;

/// What the pane asks of the workspace.
#[derive(Clone, Debug)]
pub enum TutorEvent {
    /// Keys of the pane's saved state (`lesson`, `threadId`).
    State(Map<String, Value>),
    /// What its chat asks of the workspace (links, notes, reveals).
    Chat(ChatEvent),
    /// Open the lesson (its note's path) in Learn.
    OpenLesson(String),
}

pub struct TutorPane {
    vault: Option<PathBuf>,
    /// The window's workspace, for its chat pane (`ChatPane::new_in`).
    workspace: Option<crate::chat::workspace_api::Workspace>,
    pub focus_handle: FocusHandle,
    library: Library,
    scheduler: Rc<Scheduler>,
    loaded: bool,
    /// The lesson shown (its note's path).
    lesson: Option<String>,
    /// The chat to show once the lessons are read (the saved state's, or Add to Tutor's).
    wanted: Option<String>,
    chat: Option<Entity<ChatPane>>,
    chat_events: Option<Subscription>,
    /// Chips for the composer, waiting for the chat pane to be made.
    pending: Vec<ContextRecord>,
    /// Pictures for the composer (a marked area's), waiting likewise.
    pending_images: Vec<(String, Vec<u8>)>,
    /// Add to Tutor came before the lessons were read: start its new chat once they are.
    fresh: bool,
    notice: Option<String>,
    scanning: bool,
    rescan: bool,
    /// Scans finished (verification runs wait on it).
    pub scans: u64,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TutorEvent> for TutorPane {}

fn touches(change: &vault_index::Change) -> bool {
    let inside = |p: &String| p == learn::FOLDER || p.starts_with(&format!("{}/", learn::FOLDER));
    change.initial || change.entries.iter().any(inside) || change.changed.iter().any(inside) || change.removed.iter().any(inside)
}

impl TutorPane {
    pub fn new(
        workspace: Option<crate::chat::workspace_api::Workspace>,
        state: &Map<String, Value>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TutorPane {
        let vault = crate::appearance::vault(cx).map(Path::to_owned);
        let mut subscriptions = Vec::new();
        if let Some(vault) = &vault {
            let service = crate::index::IndexService::of(vault, cx);
            subscriptions.push(cx.subscribe(&service, |this: &mut TutorPane, _, change: &Arc<vault_index::Change>, cx| {
                if touches(change) {
                    this.scan(cx);
                }
            }));
        }
        let mut pane = TutorPane {
            vault,
            workspace,
            focus_handle: cx.focus_handle(),
            library: Library::default(),
            scheduler: Rc::new(Scheduler::default()),
            loaded: false,
            lesson: state.get("lesson").and_then(Value::as_str).map(str::to_owned),
            wanted: state.get("threadId").and_then(Value::as_str).map(str::to_owned),
            chat: None,
            chat_events: None,
            pending: Vec::new(),
            pending_images: Vec::new(),
            fresh: false,
            notice: None,
            scanning: false,
            rescan: false,
            scans: 0,
            _subscriptions: subscriptions,
        };
        pane.scan(cx);
        pane
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match &self.chat {
            Some(chat) => chat.update(cx, |chat, cx| chat.focus(window, cx)),
            None => window.focus(&self.focus_handle, cx),
        }
    }

    /// Reads the Learning folder, off the UI thread.
    fn scan(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            self.loaded = true;
            return;
        };
        if self.scanning {
            self.rescan = true;
            return;
        }
        self.scanning = true;
        let task = cx.background_executor().spawn(async move { super::explainer::reading::scan_library(&vault) });
        cx.spawn(async move |this, cx| {
            let library = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(vault) = &this.vault {
                    for data in &library.lessons {
                        for chat in data.lesson.tutor.iter().chain(&data.lesson.chats) {
                            agents::remember(vault, chat, &data.lesson.path);
                        }
                    }
                }
                this.library = library;
                this.loaded = true;
                this.scanning = false;
                this.scans += 1;
                // A lesson that went away (or none chosen yet): the first with a tutor.
                if this.lesson.as_ref().is_none_or(|l| this.library.lesson_at(l).is_none()) {
                    let first = this
                        .library
                        .lessons
                        .iter()
                        .find(|l| l.lesson.tutor.is_some())
                        .or(this.library.lessons.first())
                        .map(|l| l.lesson.path.clone());
                    if first != this.lesson {
                        this.lesson = first;
                        this.chat = None;
                        this.chat_events = None;
                        this.save_state(cx);
                    }
                }
                // Add to Tutor while reading: its new chat, shown when the chat pane is made.
                if std::mem::take(&mut this.fresh)
                    && let Some(chat) = this.start_fresh(cx)
                {
                    this.wanted = Some(chat);
                }
                // The lesson's chats may have changed (a fork, a chat started elsewhere).
                let chats = this.lesson_chats();
                if let Some(chat) = &this.chat {
                    chat.update(cx, |chat, cx| chat.set_scope(chats, cx));
                }
                if std::mem::take(&mut this.rescan) {
                    this.scan(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The lesson shown.
    pub fn lesson(&self) -> Option<&str> {
        self.lesson.as_deref()
    }

    /// The lesson's chats with the learner: its tutor, then the others.
    pub fn lesson_chats(&self) -> Vec<String> {
        let Some(li) = self.lesson.as_ref().and_then(|l| self.library.lesson_at(l)) else { return Vec::new() };
        let lesson = &self.library.lessons[li].lesson;
        lesson.tutor.iter().chain(&lesson.chats).cloned().collect()
    }

    /// The chat it shows.
    pub fn chat_id(&self, cx: &App) -> Option<String> {
        self.chat.as_ref().and_then(|c| c.read(cx).thread_id().map(str::to_owned))
    }

    fn save_state(&self, cx: &mut Context<Self>) {
        let mut state = Map::new();
        state.insert("lesson".into(), self.lesson.clone().map(Value::String).unwrap_or(Value::Null));
        cx.emit(TutorEvent::State(state));
    }

    /// Shows `lesson` and its chat `chat` (else the one used last). The
    /// chat list follows the lesson.
    pub fn set_lesson(&mut self, lesson: &str, chat: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.lesson.as_deref() != Some(lesson);
        self.lesson = Some(lesson.to_owned());
        self.notice = None;
        if changed {
            self.save_state(cx);
        }
        if !self.loaded {
            self.wanted = chat.or(self.wanted.take().filter(|_| !changed));
            cx.notify();
            return;
        }
        let chats = self.lesson_chats();
        let show =
            chat.filter(|c| chats.contains(c)).or_else(|| self.vault.as_ref().and_then(|v| agents::chat_used_last(v, lesson, &chats, cx)));
        match (&self.chat, show) {
            (Some(view), Some(show)) => {
                let view = view.clone();
                view.update(cx, |view, cx| {
                    view.set_scope(chats, cx);
                    if view.thread_id() != Some(show.as_str()) {
                        view.open_thread(Some(show), cx);
                    }
                });
            }
            // No chat yet: made at the next render, on the chat wanted.
            (_, show) => {
                self.chat = None;
                self.chat_events = None;
                self.wanted = show;
                let _ = window;
            }
        }
        cx.notify();
    }

    /// Makes the chat pane for the lesson, on its chat wanted (else the one used last).
    fn ensure_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.is_some() || !self.loaded {
            return;
        }
        let (Some(vault), Some(lesson)) = (self.vault.clone(), self.lesson.clone()) else { return };
        let chats = self.lesson_chats();
        if chats.is_empty() {
            return;
        }
        let show = self.wanted.take().filter(|c| chats.contains(c)).or_else(|| agents::chat_used_last(&vault, &lesson, &chats, cx));
        if crate::chat::hub_in(&vault, Space::Learn, cx).is_none() {
            self.notice = Some("Learn's chat store couldn't be opened.".into());
            return;
        }
        let mut state = Map::new();
        if let Some(show) = &show {
            state.insert("threadId".into(), Value::String(show.clone()));
        }
        let view = cx.new(|cx| {
            ChatPane::new_in(vault.clone(), Space::Learn, true, self.workspace.clone(), &state, window, cx)
                .expect("the Learn store opened above")
        });
        let me = cx.entity().downgrade();
        view.update(cx, |pane, cx| {
            pane.set_placeholder("Message your tutor", cx);
            pane.set_scope(chats, cx);
            pane.set_app_context(move |cx| me.upgrade().and_then(|me| me.read(cx).tutor_context(cx)));
        });
        self.chat_events = Some(cx.subscribe_in(&view, window, |this, _, event: &ChatEvent, window, cx| match event {
            ChatEvent::State(state) => {
                if let Some(Value::String(chat)) = state.get("threadId") {
                    this.chat_shown(chat, cx);
                }
                cx.emit(TutorEvent::State(state.clone()));
            }
            ChatEvent::NewChat => this.new_chat(window, cx),
            _ => cx.emit(TutorEvent::Chat(event.clone())),
        }));
        if let Some(show) = &show {
            agents::note_used(&vault, &lesson, show);
            let mut state = Map::new();
            state.insert("threadId".into(), Value::String(show.clone()));
            cx.emit(TutorEvent::State(state));
        }
        let pending = std::mem::take(&mut self.pending);
        if !pending.is_empty() {
            view.update(cx, |view, cx| view.insert_records(pending, window, cx));
        }
        let images = std::mem::take(&mut self.pending_images);
        if !images.is_empty() {
            view.update(cx, |view, cx| view.add_images(images, cx));
        }
        self.chat = Some(view);
    }

    /// A chat came up in the pane: the lesson's used last, and a fork made here joins the lesson.
    fn chat_shown(&mut self, chat: &str, cx: &mut Context<Self>) {
        let (Some(vault), Some(lesson)) = (self.vault.clone(), self.lesson.clone()) else { return };
        let chats = self.lesson_chats();
        if chats.iter().any(|c| c == chat) {
            agents::note_used(&vault, &lesson, chat);
        } else if !chats.is_empty() && agents::is_fork_of(&vault, &chats, chat, cx) {
            self.record(chat, cx);
            agents::note_used(&vault, &lesson, chat);
        }
    }

    /// Records `chat` in the lesson's `chats`, and lists it.
    fn record(&mut self, chat: &str, cx: &mut Context<Self>) {
        let (Some(vault), Some(lesson)) = (self.vault.clone(), self.lesson.clone()) else { return };
        match agents::record_chat(&vault, &lesson, chat) {
            Ok(_) => {
                if let Some(li) = self.library.lesson_at(&lesson)
                    && !self.library.lessons[li].lesson.chats.iter().any(|c| c == chat)
                {
                    self.library.lessons[li].lesson.chats.push(chat.to_owned());
                }
                let chats = self.lesson_chats();
                if let Some(view) = &self.chat {
                    view.update(cx, |view, cx| view.set_scope(chats, cx));
                }
            }
            Err(error) => self.notice = Some(format!("The lesson couldn't record its new chat: {error}")),
        }
        cx.notify();
    }

    /// New chat: another chat with the lesson's tutor, recorded in the lesson.
    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(vault), Some(lesson)) = (self.vault.clone(), self.lesson.clone()) else { return };
        let Some(li) = self.library.lesson_at(&lesson) else { return };
        let data = self.library.lessons[li].lesson.clone();
        match agents::start_side_chat(&vault, &data, cx) {
            Ok(chat) => {
                self.record(&chat, cx);
                agents::note_used(&vault, &lesson, &chat);
                if let Some(view) = self.chat.clone() {
                    view.update(cx, |view, cx| {
                        view.open_thread(Some(chat), cx);
                        view.focus(window, cx);
                    });
                }
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    /// Add to Tutor: `records` as chips in a new chat with `lesson`'s tutor
    /// (Macklin, November 1, 2026: "when i click add to tutor it should
    /// show in a new chat not the last used one"), the composer focused.
    pub fn add_in_new_chat(&mut self, lesson: &str, records: Vec<ContextRecord>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_lesson(lesson, None, window, cx);
        if !self.loaded {
            self.fresh = true;
            self.pending.extend(records);
            cx.notify();
            return;
        }
        if let Some(chat) = self.start_fresh(cx) {
            self.set_lesson(lesson, Some(chat), window, cx);
        }
        self.insert_records(records, window, cx);
    }

    /// A new side chat with the lesson's tutor, recorded in the lesson and
    /// marked used, so it's the one shown. None (with a notice) if it couldn't start.
    fn start_fresh(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let (vault, lesson) = (self.vault.clone()?, self.lesson.clone()?);
        let li = self.library.lesson_at(&lesson)?;
        let data = self.library.lessons[li].lesson.clone();
        match agents::start_side_chat(&vault, &data, cx) {
            Ok(chat) => {
                self.record(&chat, cx);
                agents::note_used(&vault, &lesson, &chat);
                Some(chat)
            }
            Err(error) => {
                self.notice = Some(error);
                None
            }
        }
    }

    /// Chips in the composer of the chat shown, focused.
    pub fn insert_records(&mut self, records: Vec<ContextRecord>, window: &mut Window, cx: &mut Context<Self>) {
        match self.chat.clone() {
            Some(view) => view.update(cx, |view, cx| view.insert_records(records, window, cx)),
            None => {
                self.pending.extend(records);
                cx.notify();
            }
        }
    }

    /// Pictures in the composer of the chat shown (a marked area's, in tutor mode).
    pub fn add_images(&mut self, images: Vec<(String, Vec<u8>)>, cx: &mut Context<Self>) {
        match self.chat.clone() {
            Some(view) => view.update(cx, |view, cx| view.add_images(images, cx)),
            None => {
                self.pending_images.extend(images);
                cx.notify();
            }
        }
    }

    /// What each message from here carries: the lesson, its stage, what
    /// the learner is looking at in an open Learn pane, and what's next.
    pub fn tutor_context(&self, cx: &App) -> Option<String> {
        let lesson = self.lesson.as_deref()?;
        let focus = agents::learn_focus_for(lesson, cx);
        agents::lesson_context(&self.library, lesson, &self.scheduler, focus.as_deref())
    }

    /// Verification runs: the chat pane.
    pub fn chat_for_test(&self) -> Option<Entity<ChatPane>> {
        self.chat.clone()
    }

    /// Verification runs: the lessons the picker offers (path, title).
    pub fn lessons_for_test(&self) -> Vec<(String, String)> {
        self.library.lessons.iter().map(|l| (l.lesson.path.clone(), l.lesson.title.clone())).collect()
    }

    fn render_header(&self, c: ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let titles: Vec<String> = self.library.lessons.iter().map(|l| l.lesson.title.clone()).collect();
        let paths: Vec<String> = self.library.lessons.iter().map(|l| l.lesson.path.clone()).collect();
        let selected = self.lesson.as_ref().and_then(|l| paths.iter().position(|p| p == l));
        let stage = selected.map(|i| self.library.lessons[i].lesson.stage.label());
        let me = cx.entity().downgrade();
        let open = self.lesson.clone();
        div()
            .flex_none()
            .h(px(44.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .child(ui::Icon::new("graduation-cap").size_px(px(16.)).color(c.muted_foreground))
            .child(
                ui::Select::new("tutor-lesson")
                    .options(titles)
                    .selected(selected)
                    .placeholder("Choose a lesson")
                    .disabled(paths.is_empty())
                    .flex_1()
                    .min_w_0()
                    .max_w(px(360.))
                    .on_change(move |index, window, cx| {
                        let Some(path) = paths.get(*index).cloned() else { return };
                        let _ = me.update(cx, |this, cx| this.set_lesson(&path, None, window, cx));
                    }),
            )
            .children(stage.map(|s| div().flex_none().truncate().text_style(ui::Type::Caption).text_color(c.muted_foreground).child(s)))
            .child(div().flex_1())
            .when_some(open, |d, lesson| {
                d.child(
                    ui::Button::new("tutor-open-lesson")
                        .icon("network")
                        .ghost()
                        .tooltip("The lesson in Learn")
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(TutorEvent::OpenLesson(lesson.clone())))),
                )
            })
    }
}

impl Render for TutorPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *ui::colors(cx);
        self.ensure_chat(window, cx);
        let body: AnyElement = match &self.chat {
            Some(chat) => div().flex_1().min_h_0().child(chat.clone()).into_any_element(),
            None => {
                let (title, description) = if !self.loaded {
                    ("Reading the lessons…", String::new())
                } else if self.library.lessons.is_empty() {
                    ("No lessons yet", "Start a lesson in Learn: its tutor talks it through with you here.".to_owned())
                } else {
                    ("No tutor yet", "This lesson has no tutor yet. Open it in Learn and start one from the Tutor popup.".to_owned())
                };
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(ui::EmptyState::new(title).icon("graduation-cap").description(description))
                    .into_any_element()
            }
        };
        div()
            .id("tutor")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(c.background)
            .text_color(c.foreground)
            .font_ui()
            .child(self.render_header(c, cx))
            .children(self.notice.clone().map(|n| div().px_3().py_1().text_style(ui::Type::Small).text_color(c.danger).child(n)))
            .child(body)
    }
}
