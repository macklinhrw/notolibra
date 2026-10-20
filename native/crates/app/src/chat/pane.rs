//! The Chat applet's pane (`src/chat/ChatPane.tsx`, `Timeline.tsx`,
//! `Composer.tsx`, `chat.css`): a header with the chat switcher, the
//! timeline as one virtualized list that follows the tail, approval cards
//! and the composer (the note editor in its compact mode) with the model
//! dropup (`model_picker`), the traits and permissions menu. A Claude chat's
//! session starts when the composer gains focus or Claude is chosen (D3).
//!
//! Rows are derived from the thread, never stored; a reply's text growing
//! remeasures its row alone, and Markdown is parsed only for rows the list
//! draws (`markdown::MessageDoc`).

use super::markdown::{MarkdownElement, MessageDoc, chat_metrics};
use super::model_picker::{self, ModelPicker, PickerEvent};
use super::{ChatHub, HubUpdate};
use crate::editor::NoteEditor;
use crate::editor::theme::Theme;
use crate::editor::view::Compact;
use crate::icons;
use crate::tools::UI_FONT;
use chat_model::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use chat_model::Role;
use note_model::palette::Var;
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use gpui_kit::component::tooltip::Tooltip;

mod composer_menu;
mod context;
mod message_menu;
mod meter;
mod queue;
mod select;
mod work_log;
pub use select::init as init_select;

/// What the pane asks of the workspace.
#[derive(Clone, Debug)]
pub enum ChatEvent {
    /// Keys of the pane's saved state (`threadId`).
    State(Map<String, Value>),
    /// A vault-relative note to open beside the chat.
    OpenNote(String),
    /// A link clicked in a message: a wiki link, vault path or web address.
    OpenLink { target: String, options: crate::workspace::LinkOptions },
}

impl EventEmitter<ChatEvent> for ChatPane {}

/// One row of the timeline, derived from the thread (`timelineEntries`).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    User(String),
    /// A reply's rows: source lines `chunk * CHUNK..` (`markdown::CHUNK`).
    Assistant(String, usize),
    /// Consecutive steps, with a version of their states.
    Work(Vec<String>, u64),
    /// "Working for 12s" while a reply runs.
    Working,
    /// A finished turn's "Worked for …" fold.
    Fold { turn: String, label: String, expanded: bool },
    /// A compaction divider, with a version of its state.
    Compaction(String, u64),
    /// A finished turn's changed files, with a version of them.
    Changes(String, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Chats,
    /// The model's traits and permissions (`ModelControls`' "More chat settings").
    Settings,
}

/// Colours the pane draws with (`chat.css`'s variables).
#[derive(Clone, Copy)]
struct Pal {
    surface: Hsla,
    text: Hsla,
    muted: Hsla,
    secondary: Hsla,
    border: Hsla,
    control_border: Hsla,
    sidebar: Hsla,
    pane: Hsla,
    hover: Hsla,
    accent: Hsla,
    accent_ink: Hsla,
    danger: Hsla,
    warning: Hsla,
    warning_surface: Hsla,
    warning_border: Hsla,
    code: Hsla,
    link: Hsla,
    green: Hsla,
    bubble: Hsla,
    tool_active: Hsla,
}

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    Rgba { r: a.r * t + b.r * (1. - t), g: a.g * t + b.g * (1. - t), b: a.b * t + b.b * (1. - t), a: a.a * t + b.a * (1. - t) }.into()
}

impl Pal {
    fn new(cx: &App) -> Pal {
        let c = crate::appearance::colors(cx);
        let surface = c[Var::NoteSurface];
        Pal {
            surface,
            text: c[Var::NoteText],
            muted: c[Var::NoteMuted],
            secondary: c[Var::NoteSecondary],
            border: c[Var::Border],
            control_border: c[Var::ControlBorder],
            sidebar: c[Var::Sidebar],
            pane: c[Var::Pane],
            hover: c[Var::Hover],
            accent: c[Var::Accent],
            accent_ink: c[Var::AccentInk],
            danger: c[Var::Danger],
            warning: c[Var::Warning],
            warning_surface: c[Var::WarningSurface],
            warning_border: c[Var::WarningBorder],
            code: c[Var::NoteCode],
            link: c[Var::NoteLink],
            green: c[Var::Green],
            bubble: mix(c[Var::NoteText], surface, 0.09),
            tool_active: c[Var::ToolActiveSurface],
        }
    }
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

/// A new chat's settings: Settings → Chat's model for new chats, keeping
/// the draft's permissions and, on the same model, its traits.
fn new_chat_settings(draft: ChatSettings) -> ChatSettings {
    let (provider, model) = model_picker::new_chat_model();
    if draft.provider == Some(provider) && draft.model == model {
        return draft;
    }
    ChatSettings { mode: draft.mode, provider: Some(provider), model, ..Default::default() }
}

pub struct ChatPane {
    vault: PathBuf,
    hub: Entity<ChatHub>,
    pub focus_handle: FocusHandle,
    thread: Option<String>,
    /// Settings for the chat the next message starts.
    draft: ChatSettings,
    list: ListState,
    rows: Vec<Row>,
    docs: HashMap<String, Rc<RefCell<MessageDoc>>>,
    pub composer: Entity<NoteEditor>,
    /// The model dropup.
    pub picker: Entity<ModelPicker>,
    /// The chat whose Claude session the composer's focus last started.
    prestarted: Option<Option<String>>,
    menu: Option<Menu>,
    error: Option<String>,
    theme: Rc<Theme>,
    width: Rc<Cell<f32>>,
    /// The pane's bounds in the window, as last drawn.
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    ticking: Option<Task<()>>,
    selecting: select::Selecting,
    composing: context::Composing,
    /// A sent prompt recalled with ↑; the meter's popover; the rewind awaiting confirmation.
    recall: Option<composer_menu::Recall>,
    meter: meter::MeterState,
    rewinding: Option<String>,
    work: work_log::WorkLog,
    /// Frame work for the performance checks: (render ms, rows rebuilt).
    pub renders: usize,
    pub last_pump_rows: usize,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for ChatPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ChatPane {
    pub fn new(vault: PathBuf, state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> Option<ChatPane> {
        let hub = super::hub(&vault, cx)?;
        let composer = cx.new(|cx| {
            let mut editor = NoteEditor::new(String::new(), cx);
            editor.set_compact(Compact { top: 12., right: 14., bottom: 4., left: 14., font_size: 14., line_height: 14. * 1.55 }, cx);
            editor
        });
        let picker = cx.new(|cx| ModelPicker::new(hub.clone(), window, cx));
        let mut subscriptions = vec![cx.subscribe_in(&hub, window, |this, _, update: &HubUpdate, window, cx| this.hub_update(update, window, cx))];
        subscriptions.push(cx.observe(&composer, |this, _, cx| {
            this.composer_changed(cx);
            cx.notify();
        }));
        let composing = context::Composing::new(&composer, cx);
        subscriptions.push(cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| this.picked(event, window, cx)));
        let composer_focus = composer.focus_handle(cx);
        subscriptions.push(cx.on_focus_in(&composer_focus, window, |this, _, cx| this.prestart(cx)));
        subscriptions.push(cx.observe_global::<crate::appearance::Appearance>(|this, cx| {
            this.theme = Rc::new(Theme::current(cx));
            this.docs.clear();
            this.list.reset(this.rows.len());
            cx.notify();
        }));
        let list = ListState::new(0, ListAlignment::Top, px(2000.));
        list.set_follow_mode(FollowMode::Tail);
        let mut pane = ChatPane {
            vault,
            hub,
            focus_handle: cx.focus_handle(),
            thread: None,
            draft: new_chat_settings(ChatSettings::default()),
            list,
            rows: Vec::new(),
            docs: HashMap::new(),
            composer,
            picker,
            prestarted: None,
            menu: None,
            error: None,
            theme: Rc::new(Theme::current(cx)),
            width: Rc::new(Cell::new(600.)),
            bounds: Rc::new(Cell::new(Bounds::default())),
            ticking: None,
            selecting: Default::default(),
            composing,
            recall: None,
            meter: Default::default(),
            rewinding: None,
            work: Default::default(),
            renders: 0,
            last_pump_rows: 0,
            _subscriptions: subscriptions,
        };
        if let Some(id) = state.get("threadId").and_then(Value::as_str) {
            pane.open_thread(Some(id.to_owned()), cx);
        }
        Some(pane)
    }

    pub fn thread_id(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    pub fn hub(&self) -> &Entity<ChatHub> {
        &self.hub
    }

    pub fn list_state(&self) -> &ListState {
        &self.list
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Shows a chat (loading it if needed), or a new one.
    pub fn open_thread(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.thread = id.clone();
        self.docs.clear();
        self.work.clear();
        self.rows.clear();
        self.list.reset(0);
        self.list.set_follow_mode(FollowMode::Tail);
        self.menu = None;
        self.error = None;
        if let Some(id) = &id {
            let loaded = self.hub.read(cx).service.engine().thread(id).is_some();
            if !loaded {
                let known = self.hub.read(cx).service.summaries().iter().any(|s| &s.id == id);
                if known {
                    self.hub.update(cx, |hub, _| hub.service.load(id));
                } else {
                    self.thread = None;
                }
            }
        }
        if self.thread.is_none() {
            self.draft = new_chat_settings(std::mem::take(&mut self.draft));
        }
        let mut state = Map::new();
        state.insert("threadId".into(), self.thread.clone().map(Value::String).unwrap_or(Value::Null));
        cx.emit(ChatEvent::State(state));
        self.rebuild(cx);
        cx.notify();
    }

    fn record<'a>(&self, cx: &'a App) -> Option<&'a ThreadRecord> {
        let id = self.thread.as_ref()?;
        self.hub.read(cx).service.engine().thread(id).map(|t| &t.record)
    }

    fn settings(&self, cx: &App) -> ChatSettings {
        self.record(cx).map(|r| r.meta.settings.clone()).unwrap_or_else(|| self.draft.clone())
    }

    fn hub_update(&mut self, update: &HubUpdate, _window: &mut Window, cx: &mut Context<Self>) {
        let update = &update.0;
        if let Some(thread) = self.thread.clone() {
            let thread = &thread;
            if update.loaded.iter().any(|(id, _)| id == thread) {
                self.rebuild(cx);
            }
            let mut structural = false;
            for change in &update.changes {
                match change {
                    ThreadChange::Timeline(id) | ThreadChange::Meta(id) | ThreadChange::Requests(id) if id == thread => structural = true,
                    ThreadChange::Delta { thread: id, message } if id == thread => {
                        if !self.delta(message, cx) {
                            structural = true;
                        }
                    }
                    ThreadChange::Removed(id) if id == thread => {
                        self.open_thread(None, cx);
                        return;
                    }
                    _ => {}
                }
            }
            if structural {
                self.rebuild(cx);
            }
        }
        if !update.errors.is_empty() {
            self.error = update.errors.last().cloned();
        }
        self.restore_held(cx);
        cx.notify();
    }

    /// A reply's text grew: its rows from the first line that can have
    /// changed are measured again. `false` when it needs another row.
    fn delta(&mut self, message: &str, cx: &mut Context<Self>) -> bool {
        let Some(found) = self.record(cx).and_then(|r| r.messages.iter().rev().find(|m| m.id == message)).cloned() else { return true };
        let Some(first) = self.rows.iter().position(|r| matches!(r, Row::Assistant(m, _) if m == message)) else { return false };
        let count = self.rows[first..].iter().take_while(|r| matches!(r, Row::Assistant(m, _) if m == message)).count();
        if super::markdown::chunks(&found.text) != count {
            return false;
        }
        // Lines before the old tail can't change.
        let changed = self.docs.get(message).map(|doc| doc.borrow().frozen_lines()).unwrap_or(0);
        self.doc(&found);
        let from = (changed / super::markdown::CHUNK).min(count - 1);
        self.list.remeasure_items(first + from..first + count);
        true
    }

    /// Derives the rows again and splices the list from the first that changed.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let rows = super::perf::time(|| super::perf::timed("derive", || self.record(cx).map(|r| work_log::derive_rows(r, &self.work)).unwrap_or_default()));
        let first = self.rows.iter().zip(&rows).position(|(a, b)| a != b).unwrap_or(self.rows.len().min(rows.len()));
        if first < self.rows.len() || rows.len() != self.rows.len() {
            self.list.splice(first..self.rows.len(), rows.len() - first);
            self.last_pump_rows = rows.len() - first;
        }
        self.rows = rows;
        let busy = self.record(cx).is_some_and(|r| r.meta.status.busy());
        if busy && self.ticking.is_none() {
            // "Working for 12s" counts up.
            self.ticking = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let alive = this.update(cx, |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| *r == Row::Working) {
                            this.list.remeasure_items(ix..ix + 1);
                            cx.notify();
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }));
        } else if !busy {
            self.ticking = None;
        }
    }

    // ---- actions ----

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().trim().to_owned();
        if text.is_empty() && !self.has_images() {
            return;
        }
        // While a reply runs, the message waits behind it.
        if self.record(cx).is_some_and(|r| r.meta.status.busy()) {
            return self.queue_composer(cx);
        }
        let thread = self.draft_thread(cx);
        let (context, images) = match self.take_context(&thread, &text, cx) {
            Ok(taken) => taken,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let client_id = uuid::Uuid::new_v4().to_string();
        let command = if images.is_empty() { Command::Send { thread, client_id, text, context, workspace: None } } else { Command::SendImages { thread, client_id, text, context, workspace: None, images } };
        let update = self.hub.update(cx, |hub, cx| hub.command(command, cx));
        if let Some(error) = update.errors.last() {
            self.error = Some(error.clone());
            return;
        }
        self.error = None;
        model_picker::remember_model(&self.settings(cx));
        self.clear_context();
        super::set_current_chat(cx.entity().downgrade(), cx);
        self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
        self.list.set_follow_mode(FollowMode::Tail);
        let _ = window;
        cx.notify();
    }

    /// The chat shown, created from the draft settings if it doesn't exist yet.
    fn draft_thread(&mut self, cx: &mut Context<Self>) -> String {
        if let Some(id) = self.thread.clone().filter(|id| self.hub.read(cx).service.engine().thread(id).is_some()) {
            return id;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let draft = self.draft.clone();
        let patch = SettingsPatch {
            mode: Some(draft.mode),
            provider: Some(draft.provider()),
            model: Some(draft.model),
            effort: Some(draft.effort),
            fast: Some(draft.fast),
            context_window: Some(draft.context_window),
            thinking: Some(draft.thinking),
        };
        self.hub.update(cx, |hub, cx| hub.command(Command::Create { id: id.clone(), settings: patch }, cx));
        self.open_thread(Some(id.clone()), cx);
        id
    }

    /// D3: a Claude chat's process starts when its composer gains focus or
    /// Claude is chosen, so the first Send has no visible start (about
    /// 250 ms). A new chat is created for it, unstored until its first message.
    pub fn prestart(&mut self, cx: &mut Context<Self>) {
        // A chat still loading isn't a draft: its settings aren't known yet.
        let loading = self.thread.is_some() && self.record(cx).is_none();
        if loading || self.settings(cx).provider() != ProviderId::Claude || self.record(cx).is_some_and(|r| r.meta.status.busy()) {
            return;
        }
        let thread = self.draft_thread(cx);
        self.prestarted = Some(Some(thread.clone()));
        self.hub.update(cx, |hub, cx| hub.command(Command::Prestart { thread }, cx));
    }

    /// The dropup chose a model (starting its traits over), or closed.
    fn picked(&mut self, event: &PickerEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let PickerEvent::Choose(provider, model) = event {
            let patch = SettingsPatch { provider: Some(*provider), model: Some(Some(model.clone())), effort: Some(None), fast: Some(None), context_window: Some(None), thinking: Some(None), ..Default::default() };
            self.configure(patch, cx);
            model_picker::remember_model(&self.settings(cx));
            self.prestart(cx);
        }
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    /// Opens or closes the model dropup.
    pub fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if self.picker.read(cx).is_open() {
            self.picker.update(cx, |picker, cx| picker.close(cx));
            return;
        }
        let settings = self.settings(cx);
        let locked = self.record(cx).is_some_and(|r| !r.messages.is_empty());
        self.picker.update(cx, |picker, cx| picker.open(settings.provider(), settings.model.clone(), locked, window, cx));
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(thread) = self.thread.clone() {
            self.hub.update(cx, |hub, cx| hub.command(Command::Interrupt { thread }, cx));
        }
    }

    pub fn respond(&mut self, request: String, decision: ApprovalDecision, cx: &mut Context<Self>) {
        if let Some(thread) = self.thread.clone() {
            let update = self.hub.update(cx, |hub, cx| hub.command(Command::Respond { thread, request, decision, answers: None }, cx));
            self.error = update.errors.last().cloned();
        }
    }

    /// The shown chat's settings, or a new chat's.
    pub fn settings_for_test(&self, cx: &App) -> ChatSettings {
        self.settings(cx)
    }

    pub fn configure_for_test(&mut self, patch: SettingsPatch, cx: &mut Context<Self>) {
        self.configure(patch, cx);
    }

    fn configure(&mut self, patch: SettingsPatch, cx: &mut Context<Self>) {
        self.menu = None;
        match self.thread.clone().filter(|id| self.hub.read(cx).service.engine().thread(id).is_some()) {
            Some(thread) => {
                let update = self.hub.update(cx, |hub, cx| hub.command(Command::Configure { thread, patch }, cx));
                self.error = update.errors.last().cloned();
            }
            None => self.draft = patch_settings(&self.draft, &patch),
        }
        cx.notify();
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_thread(None, cx);
        window.focus(&self.composer.focus_handle(cx), cx);
        // The composer may have had focus already, so no focus event starts Claude.
        self.prestart(cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    // ---- rendering ----

    fn doc(&mut self, message: &ChatMessage) -> Rc<RefCell<MessageDoc>> {
        let doc = self
            .docs
            .entry(message.id.clone())
            .or_insert_with(|| {
                Rc::new(RefCell::new(match message.context.as_ref().filter(|c| !c.is_empty()) {
                    Some(records) => MessageDoc::with_chips(&message.text, super::chips::from_records(records.clone())),
                    None => MessageDoc::new(&message.text, message.is_streaming()),
                }))
            })
            .clone();
        super::perf::timed("update", || doc.borrow_mut().update(&message.text, message.is_streaming()));
        doc
    }

    fn render_row(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = Pal::new(cx);
        let Some(row) = self.rows.get(ix).cloned() else { return div().into_any_element() };
        let width = self.width.get();
        let column = (width - 40.).min(680.).max(120.);
        let body = match row {
            Row::User(id) => {
                let Some(message) = self.record(cx).and_then(|r| r.messages.iter().find(|m| m.id == id)).cloned() else { return div().into_any_element() };
                let doc = self.doc(&message);
                let max = (column * 0.85).min(560.) - 28.;
                let group = SharedString::from(format!("chat-row-{}", message.id));
                let text = (!message.text.trim().is_empty()).then(|| self.selectable(&message.id, MarkdownElement::new(doc, self.theme.clone(), chat_metrics(), px(max)).hug(), cx));
                let images = self.message_images(&message, pal, cx);
                div()
                    .group(group.clone())
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(2.))
                    .child(div().max_w(px(max + 28.)).px(px(14.)).py(px(9.)).rounded(px(16.)).bg(pal.bubble).children(images).children(text))
                    // `.chat-meta`: time and actions on hover.
                    .child(self.meta_row(&message, group, pal, cx))
                    .into_any_element()
            }
            Row::Assistant(id, chunk) => {
                let Some(message) = self.record(cx).and_then(|r| r.messages.iter().find(|m| m.id == id)).cloned() else { return div().into_any_element() };
                let doc = self.doc(&message);
                let width = px(column - 4.);
                let start = chunk * super::markdown::CHUNK;
                let last = chunk + 1 >= super::markdown::chunks(&message.text);
                let end = if last { usize::MAX } else { start + super::markdown::CHUNK };
                let group = SharedString::from(format!("chat-row-{}", message.id));
                let text = self.selectable(&message.id, MarkdownElement::new(doc, self.theme.clone(), chat_metrics(), width).lines(start..end), cx);
                let finished = !message.is_streaming();
                div()
                    .group(group.clone())
                    .px(px(2.))
                    .child(text)
                    .when(last && finished, |d| d.child(self.meta_row(&message, group, pal, cx)))
                    .when(last && !finished, |d| d.child(div().h(px(22.))))
                    .into_any_element()
            }
            Row::Work(ids, _) => self.render_work(ix, &ids, pal, cx),
            Row::Working => self.render_working(pal, cx),
            Row::Fold { turn, label, expanded } => self.render_fold(&turn, &label, expanded, pal, cx),
            Row::Compaction(id, _) => self.render_compaction(&id, pal, cx),
            Row::Changes(turn, _) => self.render_changes(&turn, pal, cx),
        };
        // `.chat-timeline { max-width: 720px; padding: 12px 20px 20px; gap: 14px }`
        let top = if ix == 0 { 12. } else { 0. };
        // A reply's rows join seamlessly; the gap follows its last.
        let continued = matches!((self.rows.get(ix), self.rows.get(ix + 1)), (Some(Row::Assistant(a, _)), Some(Row::Assistant(b, _))) if a == b);
        let bottom = if ix + 1 == self.rows.len() { 20. } else if continued { 0. } else { 14. };
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(px(top))
            .pb(px(bottom))
            .child(div().w(px(column)).child(body))
            .into_any_element()
    }

    fn render_header(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.record(cx).map(|r| r.meta.title.clone()).unwrap_or_else(|| "New chat".into());
        let note = self.record(cx).and_then(|r| r.meta.note.clone());
        let button = |id: &'static str, icon: &str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.hover))
                .child(icons::icon(icon, 15., pal.muted))
        };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .h(px(36.))
            .flex_none()
            .px(px(6.))
            .child(button("chat-list", "panel-left").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.menu = if this.menu == Some(Menu::Chats) { None } else { Some(Menu::Chats) };
                cx.notify();
            })))
            .child(div().flex_1().min_w_0().pl(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
            .when_some(note, |d, note| {
                d.child(button("chat-note", "file-text").on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(ChatEvent::OpenNote(note.path.clone())))))
            })
            .child(button("chat-new", "message-square-plus").on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_chat(window, cx))))
    }

    fn render_empty(&self, pal: Pal, cx: &App) -> impl IntoElement {
        let agent = self.settings(cx).provider().name();
        div().flex_1().min_h_0().flex().justify_center().child(
            div()
                .mt(px(96.))
                .max_w(px(440.))
                .px(px(20.))
                .flex()
                .flex_col()
                .items_center()
                .text_size(px(13.))
                .text_color(pal.secondary)
                .child(div().mb(px(8.)).text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.text).child(format!("Think it through with {agent}")))
                .child(div().text_center().child(format!("Ask about your notes. {agent} can read your vault and the files you mention."))),
        )
    }

    fn render_provider(&self, cx: &App) -> Option<AnyElement> {
        let provider = self.settings(cx).provider();
        model_picker::provider_notice(provider, self.hub.read(cx).service.status(provider), cx)
    }

    fn render_approval(&self, approval: &ChatApproval, agent: &str, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let title = match approval.kind {
            ApprovalKind::Command => format!("{agent} wants to run a command"),
            ApprovalKind::App => format!("{agent} wants to use {}", approval.app.clone().unwrap_or_else(|| "an app".into())),
            ApprovalKind::Tool => format!("{agent} wants to: {}", approval.app.clone().unwrap_or_else(|| "use a tool".into())),
            ApprovalKind::Permissions => format!("{agent} is asking for more access"),
            ApprovalKind::Question => format!("{agent} has a question"),
            ApprovalKind::FileChange => {
                let count = approval.files.as_ref().map(Vec::len);
                format!("{agent} wants to change {}", match count {
                    Some(1) => "a file".to_owned(),
                    Some(n) => format!("{n} files"),
                    None => "some files".into(),
                })
            }
        };
        let mut card = div()
            .mb(px(8.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(pal.warning_border)
            .bg(pal.warning_surface)
            .text_size(px(13.))
            .child(div().flex().items_center().gap(px(8.)).text_color(pal.text).child(icons::icon("shield-alert", 16., pal.warning)).child(div().font_weight(FontWeight::SEMIBOLD).child(title)));
        let app_message = approval.app.as_ref().map(|app| format!("Allow {agent} to use {app}?"));
        if let Some(message) = approval.message.as_ref().filter(|m| Some(*m) != app_message.as_ref() && Some(m.as_str()) != approval.app.as_ref().map(|a| format!("Allow Codex to use {a}?")).as_deref()) {
            card = card.child(div().mt(px(6.)).text_color(pal.muted).child(message.clone()));
        }
        if let Some(reason) = &approval.reason {
            card = card.child(div().mt(px(6.)).text_color(pal.muted).child(reason.clone()));
        }
        let pre = |text: String| div().mt(px(8.)).px(px(10.)).py(px(8.)).rounded(px(6.)).bg(pal.code).font_family("Menlo").text_size(px(12.)).child(text);
        if let Some(command) = &approval.command {
            let shown = command.strip_prefix("/bin/zsh -lc ").or_else(|| command.strip_prefix("/bin/bash -lc ")).or_else(|| command.strip_prefix("/bin/sh -lc ")).unwrap_or(command);
            let shown = shown.trim_matches(|c| c == '\'' || c == '"');
            card = card.child(pre(shown.to_owned()));
        }
        if let Some(permissions) = &approval.permissions {
            card = card.child(pre(permissions.clone()));
        }
        if let Some(files) = &approval.files {
            let mut list = div().mt(px(8.)).flex().flex_col().font_family("Menlo").text_size(px(12.));
            for file in files {
                let kind = match file.kind {
                    FileChangeKind::Add => "new",
                    FileChangeKind::Delete => "delete",
                    FileChangeKind::Update => "edit",
                };
                list = list.child(div().flex().gap(px(8.)).child(file.path.clone()).child(div().text_color(pal.muted).font_family(UI_FONT).child(kind)));
            }
            card = card.child(list);
        }
        let mut footer = div().mt(px(10.)).flex().justify_end().flex_wrap().gap(px(6.));
        for (index, choice) in approval.offered().into_iter().enumerate() {
            let request = approval.request_id.clone();
            let primary = choice == ApprovalDecision::Accept;
            let id = SharedString::from(format!("approval-{}-{index}", approval.request_id));
            footer = footer.child(
                div()
                    .id(id)
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .border_1()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(primary, |d| d.bg(pal.accent).border_color(pal.accent).text_color(pal.accent_ink))
                    .when(!primary, |d| d.bg(pal.surface).border_color(pal.control_border).text_color(pal.text).hover(move |s| s.bg(pal.hover)))
                    .child(choice.label())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.respond(request.clone(), choice, cx))),
            );
        }
        card.child(footer).into_any_element()
    }

    fn render_menu(&self, menu: Menu, pal: Pal, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.settings(cx);
        let models = self.hub.read(cx).service.status(settings.provider()).models.clone();
        let option = |id: SharedString, label: String, detail: Option<String>, checked: bool| {
            div()
                .id(id)
                .flex()
                .items_start()
                .gap(px(6.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(pal.tool_active))
                .child(div().w(px(14.)).pt(px(2.)).child(if checked { icons::icon("check", 13., pal.text).into_any_element() } else { div().into_any_element() }))
                .child(div().flex().flex_col().min_w_0().child(div().text_color(pal.text).child(label)).when_some(detail, |d, detail| d.child(div().text_size(px(12.)).text_color(pal.muted).child(detail))))
        };
        let heading = |text: &str| div().px(px(8.)).py(px(4.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(pal.muted).child(text.to_owned());
        let mut body = div().flex().flex_col().gap(px(1.));
        match menu {
            Menu::Settings => {
                // The chosen model's traits (T3 TraitsPicker), then permissions.
                for t in chat_model::models::traits(settings.provider(), &settings, chat_model::models::chosen(&settings, &models)) {
                    body = body.child(heading(t.label));
                    for choice in t.options.clone() {
                        let patch = t.patch(&choice.id);
                        let id = SharedString::from(format!("trait-{}-{}", t.label, choice.id));
                        body = body.child(option(id, choice.label.clone(), choice.description.clone(), t.value == choice.id).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.configure(patch.clone(), cx))));
                    }
                }
                body = body.child(heading("Permissions"));
                for mode in RuntimeMode::ALL {
                    body = body.child(option(format!("mode-{}", mode.label()).into(), mode.label().into(), Some(mode.description().into()), settings.mode == mode).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.configure(SettingsPatch { mode: Some(mode), ..Default::default() }, cx),
                    )));
                }
            }
            Menu::Chats => {
                body = body.child(heading("Chats"));
                body = body.child(option("chat-menu-new".into(), "New chat".into(), None, self.thread.is_none()).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_chat(window, cx))));
                let now = now_ms();
                for summary in self.hub.read(cx).service.summaries().into_iter().take(40) {
                    let id = summary.id.clone();
                    let detail = format!("{} · {}", chat_model::lifecycle::short_time(summary.last_activity_at, now), summary.preview);
                    body = body.child(option(format!("chat-menu-{}", summary.id).into(), summary.title.clone(), Some(detail), self.thread.as_deref() == Some(summary.id.as_str())).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.open_thread(Some(id.clone()), cx),
                    )));
                }
            }
        }
        div()
            .id("chat-menu")
            .w(px(280.))
            .max_h(px(360.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(pal.border)
            .bg(pal.pane)
            .shadow_lg()
            .text_size(px(13.))
            .font_family(UI_FONT)
            .occlude()
            .child(body)
            .into_any_element()
    }

    fn render_composer(&self, pal: Pal, busy: bool, focused: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings(cx);
        let provider = settings.provider();
        let status = self.hub.read(cx).service.status(provider);
        let model = chat_model::models::chosen(&settings, &status.models).cloned();
        let model_label = model.as_ref().map(|m| m.label.clone()).or(settings.model.clone()).unwrap_or_else(|| "Choose model".into());
        let traits = chat_model::models::traits(provider, &settings, model.as_ref());
        let editor_height = f32::from(self.composer.read(cx).content_height()).clamp(48., 240.);
        let empty = self.composer.read(cx).text().is_empty() && !self.has_images();
        let ready = status.state == ProviderState::Ready;
        let send_button = div().flex().items_center().gap(px(2.)).children(self.render_meter(pal, cx)).child(self.render_send_buttons(pal, busy, empty, ready, cx));
        let editor = div()
            .id("chat-composer-editor")
            .h(px(editor_height))
            .child(self.composer.clone())
            .capture_action(cx.listener(|this, _: &crate::editor::view::Enter, window, cx| {
                if this.menu_key(context::MenuKey::Choose, window, cx) {
                    cx.stop_propagation();
                } else if !this.composer.read(cx).menu_open() {
                    cx.stop_propagation();
                    this.send(window, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::ShiftEnter, _, cx| {
                cx.stop_propagation();
                this.composer.update(cx, |editor, cx| editor.newline(cx));
            }));
        let editor = self.context_handlers(editor, pal, cx);
        let placeholder = self.composer.read(cx).text().is_empty().then(|| {
            div()
                .absolute()
                .top(px(12.))
                .left(px(14.))
                .text_size(px(14.))
                .text_color(pal.muted)
                .child("Ask about your notes (@ to attach one)")
        });
        div()
            .relative()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(if focused { mix(pal.accent, pal.control_border, 0.55) } else { pal.control_border })
            .bg(pal.sidebar)
            .shadow_md()
            .children(self.mention_menu(pal, cx))
            .children(self.draft_strip(pal, cx))
            .child(div().relative().child(editor).children(placeholder))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .min_w_0()
                            .child(self.context_buttons(pal, cx))
                            .child(model_picker::trigger(provider, model_label, cx).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_picker(window, cx))))
                            .child(model_picker::traits_trigger(&traits, cx).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.picker.update(cx, |picker, cx| picker.close(cx));
                                this.menu = if this.menu == Some(Menu::Settings) { None } else { Some(Menu::Settings) };
                                cx.notify();
                            }))),
                    )
                    .child(send_button),
            )
    }
}

impl Render for ChatPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        super::perf::time(|| super::perf::timed("render", || self.render_pane(window, cx)))
    }
}

impl ChatPane {
    fn render_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.renders += 1;
        let pal = Pal::new(cx);
        let record = self.record(cx).cloned();
        let busy = record.as_ref().is_some_and(|r| r.meta.status.busy());
        let loading = self.thread.as_ref().is_some_and(|id| self.hub.read(cx).service.is_loading(id));
        let measure = {
            let cell = self.width.clone();
            let pane_bounds = self.bounds.clone();
            let entity = cx.entity().downgrade();
            canvas(
                move |bounds, _, cx| {
                    pane_bounds.set(bounds);
                    let width = f32::from(bounds.size.width);
                    if (cell.get() - width).abs() > 0.5 {
                        cell.set(width);
                        let _ = entity.update(cx, |this, cx| {
                            this.list.remeasure();
                            cx.notify();
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let timeline = if record.as_ref().is_some_and(|r| !r.messages.is_empty()) {
            div().flex_1().min_h_0().child(list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx))).size_full()).into_any_element()
        } else if loading {
            div().flex_1().into_any_element()
        } else {
            self.render_empty(pal, cx).into_any_element()
        };
        let agent = record.as_ref().map(|r| r.provider().name()).unwrap_or("Codex");
        let approvals: Vec<ChatApproval> = self.thread.as_ref().and_then(|id| self.hub.read(cx).service.engine().thread(id)).map(|t| t.approvals.clone()).unwrap_or_default();
        let mut bottom = div().flex_none().px(px(16.)).pb(px(14.)).flex().justify_center();
        let mut shell = div().relative().w_full().max_w(px(720.));
        if let Some(notice) = self.render_provider(cx) {
            shell = shell.child(notice);
        }
        shell = shell.children(self.render_usage_banner(pal, cx)).children(self.render_resume_banner(pal, cx)).children(self.render_queue(pal, cx)).children(self.render_rewind_card(pal, cx));
        for approval in &approvals {
            shell = shell.child(self.render_approval(approval, agent, pal, cx));
        }
        if let Some(error) = record.as_ref().and_then(|r| r.meta.error.clone()).filter(|_| !busy).or(self.error.clone()) {
            shell = shell.child(div().mb(px(8.)).px(px(4.)).text_size(px(12.)).text_color(pal.danger).child(error));
        }
        let focused = self.composer.focus_handle(cx).is_focused(window);
        // An inactive window gets no focus events (hidden runs, or focus moved
        // while the app was in the background): a focused composer is enough,
        // once per chat.
        if focused && self.prestarted.as_ref() != Some(&self.thread) && !loading && self.settings(cx).provider() == ProviderId::Claude {
            self.prestarted = Some(self.thread.clone());
            cx.defer_in(window, |this, _, cx| this.prestart(cx));
        }
        shell = shell.child(self.render_composer(pal, busy, focused, cx));
        if let Some(menu) = self.menu.filter(|m| *m != Menu::Chats) {
            shell = shell.child(div().absolute().bottom(px(64.)).left(px(4.)).child(self.render_menu(menu, pal, cx)));
        }
        if self.picker.read(cx).is_open() {
            shell = shell.child(div().absolute().bottom(px(64.)).left(px(4.)).child(self.picker.clone()));
        }
        if let Some(popover) = self.render_meter_popover(pal, cx) {
            shell = shell.child(div().absolute().bottom(px(64.)).right(px(4.)).child(popover));
        }
        bottom = bottom.child(shell);
        let mut root = div()
            .id("chat-pane")
            .key_context("ChatPane")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::copy_selection))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| this.press_elsewhere(cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.select_move(event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| this.select_up(event, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.surface)
            .text_color(pal.text)
            .font_family(UI_FONT)
            .child(measure)
            .child(self.render_header(pal, cx))
            .child(timeline)
            .child(bottom);
        if self.menu == Some(Menu::Chats) {
            root = root.child(div().absolute().top(px(36.)).left(px(6.)).child(self.render_menu(Menu::Chats, pal, cx)));
        }
        let _ = window;
        root
    }
}
