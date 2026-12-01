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
use ::ui::StyledExt as _;
use chat_model::Role;
use chat_model::*;
use gpui_kit::{prelude::FluentBuilder as _, *};
use serde_json::{Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

mod agents;
mod approvals;
mod attach;
mod block_actions;
mod chat_actions;
mod chat_list;
mod chat_search;
mod chip_paste;
mod cite;
mod closed;
mod compact;
mod composer_menu;
mod context;
mod delegates;
mod drafts;
mod find_bar;
pub mod follow_up;
mod goal;
mod hero;
mod keys;
mod limits;
mod mention_chats;
mod message_menu;
mod meter;
mod minimap;
mod paste;
pub mod picture_actions;
mod pictures;
mod position;
pub mod probe;
mod proposal_card;
mod questions;
mod queue;
mod reveal;
pub(crate) mod select;
pub mod session;
mod share;
mod side_chats;
mod stash;
mod status;
mod tab_requests;
mod timeline_keys;
mod typing_guard;
mod undo;
mod user_message;
mod visuals;
mod work_log;
pub use chat_actions::ChatAction;
pub use follow_up::SendAction;
pub use position::{forget_positions_for_test, position_kept_for_test};
pub use status::pending_count;

/// What the pane asks of the workspace.
#[derive(Clone, Debug)]
pub enum ChatEvent {
    /// Keys of the pane's saved state (`threadId`).
    State(Map<String, Value>),
    /// A vault-relative note to open beside the chat.
    OpenNote(String),
    /// A link clicked in a message: a wiki link, vault path or web address.
    OpenLink { target: String, options: crate::host::LinkOptions },
    /// Reveal in Files or Finder a file a step or a turn changed (a
    /// vault-relative or absolute path): its right-click menu.
    Reveal { path: String, place: crate::file_actions::RevealIn },
    /// Reveal in Files or Finder the file a message's link goes to.
    /// A link's right-click menu row (`file_actions::link_rows`): a reply's
    /// link or a step's file, as written (an agent's absolute path or
    /// `path:line` too; the workspace reads it as `chat::links::agent_target`).
    LinkAction { target: String, action: crate::file_actions::LinkAction },
    /// New chat in an embedded pane: the embedding applet makes it.
    NewChat,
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
    /// "Thinking" at the end while the agent works with nothing to show.
    Thinking,
    /// A finished turn's "Worked for …" fold.
    Fold {
        turn: String,
        label: String,
        expanded: bool,
    },
    /// A compaction divider, with a version of its state.
    Compaction(String, u64),
    /// A finished turn's changed files, with a version of them.
    Changes(String, u64),
    /// A visual an agent showed (`html_render`): its step's id and its own.
    Visual {
        step: String,
        visual: String,
    },
    /// Proposed task changes (`proposal_card`): the latest step that named
    /// the proposal, and the proposal's id.
    Proposal {
        step: String,
        proposal: String,
    },
    /// What the chat is doing now, at the end (`status`): background work
    /// and the queue, with a version of them.
    Foot(u64),
    /// A model or effort change (`chat_model::engine::Switch`), with a version.
    Divider(String, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    /// Permissions: the composer's chip and ⇧⌘A (`keys`). The model's
    /// traits are in the model picker's effort column.
    Permissions,
}

/// Colours the pane draws with (`chat.css`'s variables).
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    Rgba { r: a.r * t + b.r * (1. - t), g: a.g * t + b.g * (1. - t), b: a.b * t + b.b * (1. - t), a: a.a * t + b.a * (1. - t) }.into()
}

/// The composer's text inset (T3's `px-4 pt-4`).
const COMPOSER_INSET: f32 = 16.;

/// The chat's lane: timeline, composer, foot and banners share one column
/// (T3 Code's `--chat-content-max-width: 46rem`, upstream 67eebaca2).
pub(super) const CHAT_LANE: f32 = 736.;

/// The space each side of the lane in a pane `width` wide: 12 px below
/// 640 px, 48 px from there (T3's `px-3 sm:px-12`; the minimap sits in it).
pub(super) fn gutter(width: f32) -> f32 {
    if width < 640. { 12. } else { 48. }
}

/// The lane's width in a pane `width` wide, at most `max`
/// (Settings → Chat, "Chat width": `CHAT_LANE`, wide or the whole pane).
pub(super) fn lane(width: f32, max: f32) -> f32 {
    (width - 2. * gutter(width)).min(max).max(120.)
}

/// The space under a timeline row before the next (T3 Code's
/// `MessagesTimeline` row padding at 67eebaca2): a message 16, back-to-back
/// messages you sent 4, a reply still being written 8, a fold or the live
/// header 6, steps 8.
fn row_gap(row: &Row, next: Option<&Row>, finished: bool) -> f32 {
    match (row, next) {
        (_, None) => 20.,
        (Row::User(_), Some(Row::User(_))) => 4.,
        (Row::User(_), _) => 16.,
        (Row::Assistant(a, _), Some(Row::Assistant(b, _))) if a == b => 0.,
        (Row::Assistant(..), _) => {
            if finished {
                16.
            } else {
                8.
            }
        }
        (Row::Fold { .. } | Row::Working, _) => 6.,
        (Row::Thinking, _) => 8.,
        (Row::Work(..), _) => 8.,
        (Row::Compaction(..) | Row::Changes(..) | Row::Divider(..), _) => 6.,
        (Row::Visual { .. } | Row::Proposal { .. } | Row::Foot(_), _) => 16.,
    }
}

/// The user's message bubble: the note's text a step into its surface.
fn bubble(pal: &::ui::Colors) -> Hsla {
    mix(pal.document_foreground, pal.document, 0.09)
}

/// A message an applet sent rather than the user: `<learn_event
/// type="quiz_taken" summary="…">…</learn_event>`. Its label (the type in
/// words) and summary.
pub fn app_event(text: &str) -> Option<(String, Option<String>)> {
    let head = text.trim_start().strip_prefix("<learn_event")?;
    let head = &head[..head.find('>')?];
    let attr = |name: &str| {
        let at = head.find(&format!("{name}=\""))? + name.len() + 2;
        let end = head[at..].find('"')?;
        Some(head[at..at + end].to_owned())
    };
    let kind = attr("type").unwrap_or_else(|| "update".into()).replace('_', " ");
    let mut label = kind.clone();
    if let Some(first) = label.get(..1) {
        label = format!("{}{}", first.to_uppercase(), &kind[1..]);
    }
    Some((label, attr("summary").filter(|s| !s.is_empty())))
}

/// A chat this one started, reporting that it ended (`wake:<chat>:<turn>`,
/// `chat_model::delegation::wake_text`): its title and status word. In
/// Learn's chats it shows as a one-line notice without its text
/// ([`ChatPane::hide_reports`]).
pub fn agent_report(id: &str, text: &str) -> Option<(String, String)> {
    id.strip_prefix("wake:")?;
    let title = text.split_once('“').and_then(|(_, rest)| rest.split_once('”')).map_or("A chat it started", |(t, _)| t).to_owned();
    let status = text.split_once("ended [").and_then(|(_, rest)| rest.split_once(']')).map_or("ended", |(s, _)| s).to_owned();
    Some((title, status))
}

/// The mark above a message the app sent on someone's behalf: its icon,
/// label and tooltip. None for what you typed.
fn origin_mark(message: &ChatMessage) -> Option<(&'static str, String, &'static str)> {
    use chat_model::origin::MessageOrigin;
    match message.origin() {
        MessageOrigin::User | MessageOrigin::App => None,
        MessageOrigin::Wake => {
            let (title, status) = agent_report(&message.id, &message.text).unwrap_or(("A chat it started".into(), "ended".into()));
            Some((
                "bot",
                format!("Report · {title} {status}"),
                "Sent by Notolibra when a chat this one started ended, so its agent can read the result",
            ))
        }
        MessageOrigin::Schedule => Some(("calendar-clock", "Scheduled run".into(), "Sent by Notolibra on the chat’s schedule")),
        MessageOrigin::Resume => Some(("rotate-ccw", "Resumed".into(), "Sent by Notolibra to pick up a reply that was cut off")),
        MessageOrigin::Agent => Some(("bot", "From an agent".into(), "Sent by the agent of another chat")),
    }
}

fn now_ms() -> Millis {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0)
}

/// A new chat's settings: Settings → Chat's model and permissions for new
/// chats, keeping, on the same model, the draft's traits. (Until October
/// 21, 2026 a new chat kept the draft's permissions.)
/// A new chat's settings: Settings → Chat's model with its traits and
/// permissions. With Automatic, a draft already on the last-used model
/// keeps its own traits.
fn new_chat_settings(draft: ChatSettings) -> ChatSettings {
    let mode = model_picker::new_chat_mode();
    let choice = model_picker::new_chat_model();
    if model_picker::new_chat_setting().is_none() && draft.provider == Some(choice.provider) && draft.model == choice.model {
        return ChatSettings { mode, ..draft };
    }
    ChatSettings { extra: draft.extra, ..choice.settings(mode) }
}

pub struct ChatPane {
    vault: PathBuf,
    hub: Entity<ChatHub>,
    /// Shown inside another applet (Learn's tutor popup): New chat asks the
    /// applet for one ([`ChatEvent::NewChat`]); the agents' chats it opens
    /// stay in it.
    embedded: bool,
    /// Learn's chats: the reports of chats the tutor started (quiz writers,
    /// explainer agents) show as a notice, not their text, since they give
    /// away answers (November 1, 2026: Macklin asked "I don't want to be
    /// able to see those because they often contain spoilers or answers").
    /// The tutor still reads them.
    pub(super) hide_reports: bool,
    /// The chats its list shows, when an embedding applet narrows it (a
    /// lesson's chats); `None` lists the space's.
    scope: Option<Vec<String>>,
    /// The composer's placeholder, when an embedding applet gives its own.
    placeholder: Option<SharedString>,
    /// What an embedding applet adds to each message's `<workspace_state>`
    /// (Learn: the lesson, its stage, what the learner is looking at).
    app_context: Option<Rc<dyn Fn(&App) -> Option<String>>>,
    pub focus_handle: FocusHandle,
    thread: Option<String>,
    /// Settings for the chat the next message starts.
    draft: ChatSettings,
    list: ListState,
    rows: Vec<Row>,
    docs: HashMap<String, Rc<RefCell<MessageDoc>>>,
    /// What each reply being written shows so far, and when it was last
    /// released ([`Self::shown`]).
    released: HashMap<String, (usize, std::time::Instant)>,
    /// Wakes the pane when held text is due ([`Self::shown`]).
    release_timer: Option<Task<()>>,
    pub composer: Entity<NoteEditor>,
    /// The model dropup.
    pub picker: Entity<ModelPicker>,
    /// The chat whose Claude session the composer's focus last started.
    prestarted: Option<Option<String>>,
    menu: Option<Menu>,
    error: Option<String>,
    /// The error last closed; it stays hidden until another comes.
    error_dismissed: Option<String>,
    theme: Rc<Theme>,
    /// Replies' colours (`markdown::reply_theme`).
    reply_theme: Rc<Theme>,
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
    /// Whether the timeline shows its last row.
    at_end: bool,
    work: work_log::WorkLog,
    /// The visuals drawn in the chat's replies, by visual id (`visuals`).
    visuals: visuals::Visuals,
    /// The proposals' Organize state it redraws its cards for (`proposal_card`).
    proposal_watch: proposal_card::ProposalWatch,
    answering: questions::Answering,
    /// Requests held back while you type (`typing_guard`), and its timer.
    typing_guard: typing_guard::TypingGuard,
    guard_timer: Option<Task<()>>,
    /// A queued message being edited in place (`queue`).
    queue_edit: Option<queue::QueueEdit>,
    /// Enter while the chat was still loading: it sends once it has loaded.
    send_when_loaded: bool,
    /// The prompt stash's menu (`stash`), and the composer's bounds it opens above.
    stash_menu: Option<stash::StashMenu>,
    /// A visual shown full screen (`visuals`).
    full_visual: Option<WeakEntity<crate::learn::LearnPane>>,
    /// Settings → Chat, "Wrap code in replies", as the docs were made with.
    code_wrap: bool,
    /// The list action's Undo (`undo`), and its expiry.
    undo: Option<undo::UndoNotice>,
    undo_timer: Option<Task<()>>,
    composer_bounds: Rc<Cell<Bounds<Pixels>>>,
    drafts: drafts::Drafts,
    /// The chats viewed before and after this one (⌘[ ⌘], Vim's `H` `L`
    /// and ⌃O ⌃I in the timeline; `timeline_keys`).
    nav: timeline_keys::ChatHistory,
    /// The timeline's scroll keys' motion (`timeline_keys`).
    key_scroll: app_core::key_scroll::KeyScroll,
    /// Where each chat was left (`position`).
    position: position::Restore,
    chats: chat_list::ChatList,
    details: agents::Details,
    pub minimap: Entity<minimap::Minimap>,
    /// The timeline's bounds as last drawn (the minimap sits in its gutter).
    timeline_bounds: Rc<Cell<Bounds<Pixels>>>,
    queue_view: queue::QueueView,
    /// Find in chat (⌘F).
    find: find_bar::FindState,
    /// Searching messages across chats from the list; going to a message; Cite's comment.
    list_search: chat_search::ListSearch,
    reveal: reveal::Reveal,
    citing: cite::Citing,
    /// Vim mode: the timeline's current message (`timeline_keys`).
    vim_message: Option<String>,
    /// An empty chat's centred composer, and its slide down (`hero`).
    hero: hero::Hero,
    /// Long messages you sent, shown whole (`user_message`).
    user_messages: user_message::UserMessages,
    /// The lane's widest when last drawn: a new "Chat width" measures the rows again.
    lane_seen: f32,
    /// Frame work for the performance checks: (render ms, rows rebuilt).
    pub renders: usize,
    pub last_pump_rows: usize,
    _subscriptions: Vec<Subscription>,
}

impl Drop for ChatPane {
    fn drop(&mut self) {
        self.write_drafts();
        self.leave_position();
    }
}

impl Focusable for ChatPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ChatPane {
    pub fn new(
        vault: PathBuf,
        workspace: Option<crate::chat::workspace_api::Workspace>,
        state: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ChatPane> {
        Self::new_in(vault, super::Space::Chat, false, workspace, state, window, cx)
    }

    /// A pane on a space's chats; `embedded` for one inside another applet
    /// (its `threadId` in `state`). `workspace` is the window's, which the
    /// composer reads for everything it knows of the app: `@`'s open tabs
    /// and their order, Share what's open, live captures. Every pane gets
    /// it, embedded or not, so an applet's chat behaves as the Chat
    /// applet's does; None only off the workspace (an agent's own window).
    pub fn new_in(
        vault: PathBuf,
        space: super::Space,
        embedded: bool,
        workspace: Option<crate::chat::workspace_api::Workspace>,
        state: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<ChatPane> {
        let hub = super::hub_in(&vault, space, cx)?;
        // Its chat stays in memory while it shows it (`unload`).
        let view = cx.entity().downgrade();
        hub.update(cx, |hub, _| hub.add_view(view));
        let composer = cx.new(|cx| {
            let mut editor = NoteEditor::new(String::new(), cx);
            editor.set_compact(
                Compact {
                    top: COMPOSER_INSET,
                    right: COMPOSER_INSET,
                    bottom: 4.,
                    left: COMPOSER_INSET,
                    font_size: 14.,
                    line_height: 14. * 1.55,
                },
                cx,
            );
            editor
        });
        let picker = cx.new(|cx| ModelPicker::new(hub.clone(), window, cx));
        // The picker docks the chat's effort column and footer (T3 67eebaca2).
        let me = cx.entity().downgrade();
        let resized = me.clone();
        picker.update(cx, |picker, _| {
            picker.set_dock(move |cx| me.upgrade().map(|pane| pane.read(cx).picker_dock(cx)));
            picker.on_resize(move |cx| {
                let _ = resized.update(cx, |_, cx| cx.notify());
            });
        });
        let mut subscriptions =
            vec![cx.subscribe_in(&hub, window, |this, _, update: &HubUpdate, window, cx| this.hub_update(update, window, cx))];
        // The pencil on a citation chip edits its comment (`cite`).
        subscriptions.push(cx.subscribe_in(&composer, window, |this, _, event: &crate::editor::view::EditorEvent, window, cx| {
            if let crate::editor::view::EditorEvent::ChipAction { at } = event {
                this.edit_cite_at(*at as usize, window, cx);
            }
        }));
        subscriptions.push(cx.observe(&composer, |this, _, cx| {
            this.composer_changed(cx);
            this.draft_changed(cx);
            cx.notify();
        }));
        let composing = context::Composing::new(&composer, workspace, cx);
        let chats = chat_list::ChatList::new(state, window, cx);
        subscriptions.push(cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| this.picked(event, window, cx)));
        // A request to act in a web tab shows on the composer (`tab_requests`).
        let tab_control = crate::chat::tab_control::TabControl::entity(cx);
        subscriptions.push(cx.observe(&tab_control, |_, _, cx| cx.notify()));
        let composer_focus = composer.focus_handle(cx);
        subscriptions.push(cx.on_focus_in(&composer_focus, window, |this, _, cx| {
            this.typing_guard.focus();
            this.prestart(cx);
        }));
        // Requests held while you typed show once the composer loses focus (`typing_guard`).
        subscriptions.push(cx.on_blur(&composer_focus, window, |this, _, cx| this.release_requests(true, cx)));
        subscriptions.push(cx.observe_global::<crate::appearance::Appearance>(|this, cx| {
            this.theme = Rc::new(Theme::current(cx));
            this.code_wrap = crate::appearance::settings(cx).chat_code_wrap;
            this.docs.clear();
            this.list.reset(this.rows.len());
            cx.notify();
        }));
        let list = ListState::new(0, ListAlignment::Top, px(2000.));
        list.set_follow_mode(FollowMode::Tail);
        let me = cx.entity().downgrade();
        let minimap = cx.new(|_| minimap::Minimap::new(list.clone(), me));
        // "Scroll to end" shows while the last row is out of view; the
        // minimap marks the turns on screen.
        let pane = cx.entity().downgrade();
        let map = minimap.downgrade();
        list.set_scroll_handler(move |event, _, cx| {
            let at_end = event.is_following_tail || event.visible_range.end >= event.count;
            let pane = pane.clone();
            let map = map.clone();
            cx.defer(move |cx| {
                let _ = map.update(cx, |_, cx| cx.notify());
                let _ = pane.update(cx, |this, cx| {
                    // Quote follows its selection as the list scrolls.
                    if this.at_end != at_end || this.has_selection() {
                        this.at_end = at_end;
                        cx.notify();
                    }
                    this.position_scrolled(cx);
                });
            });
        });
        let mut pane = ChatPane {
            vault,
            hub,
            hide_reports: space == super::Space::Learn,
            embedded,
            scope: None,
            placeholder: None,
            app_context: None,
            focus_handle: cx.focus_handle(),
            thread: None,
            draft: new_chat_settings(ChatSettings::default()),
            list,
            rows: Vec::new(),
            docs: HashMap::new(),
            released: HashMap::new(),
            release_timer: None,
            composer,
            picker,
            prestarted: None,
            menu: None,
            error: None,
            error_dismissed: None,
            theme: Rc::new(Theme::current(cx)),
            reply_theme: Rc::new({
                // Mermaid in replies, in the notes' colours (`markdown::details`):
                // the reply theme's fills are translucent, which a diagram can't take.
                let theme = Theme::current(cx);
                super::markdown::set_diagram_palette(&theme);
                super::markdown::reply_theme(&theme)
            }),
            width: Rc::new(Cell::new(600.)),
            bounds: Rc::new(Cell::new(Bounds::default())),
            ticking: None,
            selecting: Default::default(),
            composing,
            recall: None,
            meter: Default::default(),
            rewinding: None,
            at_end: true,
            work: Default::default(),
            visuals: Default::default(),
            proposal_watch: Default::default(),
            answering: Default::default(),
            typing_guard: Default::default(),
            guard_timer: None,
            queue_edit: None,
            send_when_loaded: false,
            stash_menu: None,
            full_visual: None,
            code_wrap: crate::appearance::settings(cx).chat_code_wrap,
            undo: None,
            undo_timer: None,
            composer_bounds: Default::default(),
            drafts: Default::default(),
            nav: Default::default(),
            key_scroll: Default::default(),
            position: Default::default(),
            chats,
            details: Default::default(),
            minimap,
            timeline_bounds: Default::default(),
            queue_view: Default::default(),
            find: Default::default(),
            list_search: Default::default(),
            reveal: Default::default(),
            citing: Default::default(),
            renders: 0,
            last_pump_rows: 0,
            vim_message: None,
            hero: Default::default(),
            user_messages: Default::default(),
            lane_seen: CHAT_LANE,
            _subscriptions: subscriptions,
        };
        // Vim mode (docs/keymaps.md → Vim mode in editors): the composer
        // starts in insert, Enter in normal mode sends, the footer shows the
        // mode, and a second Escape returns focus to the chat. Embedded
        // chats (the Learn tutor) are this same pane.
        let focus = pane.focus_handle.clone();
        pane.composer.update(cx, |editor, _| {
            editor.set_vim_starts_insert(true);
            // render_composer draws it as tall as its text, up to 240.
            editor.set_grows_to(px(240.));
            editor.set_vim_enter_passes(true);
            editor.set_vim_hosted_badge(true);
            editor.set_vim_up_focus(focus.clone());
            editor.set_vim_escape_focus(focus);
        });
        pane.restore_details(state);
        pane.composing.unshared = state.get("chatWorkspace") == Some(&Value::Bool(false));
        match state.get("threadId").and_then(Value::as_str) {
            Some(id) => pane.open_thread(Some(id.to_owned()), cx),
            None => pane.load_draft(cx),
        }
        Some(pane)
    }

    /// The composer's placeholder (an embedding applet's own wording).
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = Some(text.into());
        cx.notify();
    }

    /// Text an embedding applet adds to each message's `<workspace_state>`,
    /// read as the message is sent (whether or not the pane shares what's open).
    pub fn set_app_context(&mut self, context: impl Fn(&App) -> Option<String> + 'static) {
        self.app_context = Some(Rc::new(context));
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
        // Each chat keeps its own unsent draft (unless the draft moves into
        // the new chat being made for it).
        // An edit of a queued message ends, kept as it was.
        self.cancel_queue_edit(cx);
        if !self.drafts.carry && !std::mem::take(&mut self.drafts.skip_leave) {
            self.leave_draft(cx);
            self.forget_question();
        }
        if self.thread != id {
            self.forget_find();
            self.nav.left(self.thread.clone());
            self.typing_guard.rescope();
            self.send_when_loaded = false;
            self.chats_left(cx);
        }
        self.leave_position();
        self.thread = id.clone();
        self.docs.clear();
        self.work.clear();
        self.visuals.clear();
        self.recall_position();
        self.rows.clear();
        self.list.reset(0);
        self.list.set_follow_mode(FollowMode::Tail);
        self.at_end = true;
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
        self.load_draft(cx);
        self.guard_requests(cx);
        self.sync_question(cx);
        self.mark_visited(cx);
        cx.notify();
    }

    fn record<'a>(&self, cx: &'a App) -> Option<&'a ThreadRecord> {
        let id = self.thread.as_ref()?;
        self.hub.read(cx).service.engine().thread(id).map(|t| &t.record)
    }

    fn settings(&self, cx: &App) -> ChatSettings {
        self.record(cx).map(|r| r.meta.settings.clone()).unwrap_or_else(|| self.draft.clone())
    }

    fn hub_update(&mut self, update: &HubUpdate, window: &mut Window, cx: &mut Context<Self>) {
        let update = &update.0;
        // A deleted chat leaves nothing behind: its draft, place, order and visit (T3 1c0cc439f).
        for change in &update.changes {
            if let ThreadChange::Removed(id) = change {
                self.forget_deleted_chat(id, cx);
            }
        }
        if let Some(thread) = self.thread.clone() {
            let thread = &thread;
            if update.loaded.iter().any(|(id, _)| id == thread) {
                self.rebuild(cx);
            }
            let mut structural = false;
            if update.loaded.iter().any(|(id, _)| id == thread)
                || update.changes.iter().any(|change| match change {
                    ThreadChange::Timeline(id) | ThreadChange::Meta(id) => id == thread,
                    ThreadChange::Delta { thread: id, .. } => id == thread,
                    _ => false,
                })
            {
                self.find_content_changed(cx);
            }
            for change in &update.changes {
                match change {
                    ThreadChange::Timeline(id) | ThreadChange::Meta(id) | ThreadChange::Requests(id) | ThreadChange::Queue(id)
                        if id == thread =>
                    {
                        structural = true
                    }
                    ThreadChange::Delta { thread: id, message } if id == thread => {
                        if !self.delta(message, cx) {
                            structural = true;
                        }
                    }
                    ThreadChange::Removed(id) if id == thread => {
                        // Its draft and place went with it: nothing of it is kept on leaving.
                        self.cancel_queue_edit(cx);
                        self.forget_question();
                        self.composer.update(cx, |editor, cx| editor.set_text(String::new(), cx));
                        self.clear_context();
                        self.thread = None;
                        self.drafts.carry = false;
                        self.drafts.skip_leave = true;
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
        self.guard_requests(cx);
        self.sync_question(cx);
        self.sync_queue_edit(cx);
        if !update.loaded.is_empty() {
            self.run_pending(cx);
            // Enter pressed while it loaded: the message goes now.
            if self.send_when_loaded && self.record(cx).is_some() {
                self.send_when_loaded = false;
                self.send(window, cx);
            }
        }
        if self.record(cx).is_some_and(|r| !r.meta.status.busy())
            && update.changes.iter().any(|c| matches!(c, ThreadChange::Meta(id) if Some(id) == self.thread.as_ref()))
        {
            self.mark_visited(cx);
        }
        self.restore_held(cx);
        cx.notify();
    }

    /// A reply's text grew: its rows from the first line that can have
    /// changed are measured again. `false` when it needs another row.
    fn delta(&mut self, message: &str, cx: &mut Context<Self>) -> bool {
        let Some(found) = self.record(cx).and_then(|r| r.messages.iter().rev().find(|m| m.id == message)).cloned() else { return true };
        let found = self.shown(&found, cx);
        if found.text.trim().is_empty() {
            // Nothing released yet: no row to measure.
            return !self.rows.iter().any(|r| matches!(r, Row::Assistant(m, _) if m == message));
        }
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
        self.hold_position(cx);
        let writing: Vec<ChatMessage> = self
            .record(cx)
            .map(|r| r.messages.iter().filter(|m| m.role == Role::Assistant && m.is_streaming()).map(|m| (**m).clone()).collect())
            .unwrap_or_default();
        let shown: HashMap<String, String> = writing.iter().map(|m| (m.id.clone(), self.shown(m, cx).text)).collect();
        let mut rows = super::perf::time(|| {
            super::perf::timed("derive", || self.record(cx).map(|r| work_log::derive_rows(r, &self.work, &shown)).unwrap_or_default())
        });
        rows.extend(self.foot_version(cx).map(Row::Foot));
        Self::mark_asking(&mut rows, &self.pending_approvals(cx));
        let first = self.rows.iter().zip(&rows).position(|(a, b)| a != b).unwrap_or(self.rows.len().min(rows.len()));
        if first < self.rows.len() || rows.len() != self.rows.len() {
            self.list.splice(first..self.rows.len(), rows.len() - first);
            self.last_pump_rows = rows.len() - first;
        }
        self.rows = rows;
        self.apply_position();
        self.update_minimap(cx);
        let busy = self.record(cx).is_some_and(|r| r.meta.status.busy());
        let live = busy || self.agents_live(cx);
        if live && self.ticking.is_none() {
            // "Working for 12s" and agents' times count up.
            self.ticking = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let alive = this.update(cx, |this, cx| {
                        if let Some(ix) = this.rows.iter().position(|r| *r == Row::Working) {
                            this.list.remeasure_items(ix..ix + 1);
                        }
                        // The background line's time.
                        if let Some(ix) = this.rows.iter().position(|r| matches!(r, Row::Foot(_))) {
                            this.list.remeasure_items(ix..ix + 1);
                        }
                        for ix in this.live_agent_rows(cx) {
                            this.list.remeasure_items(ix..ix + 1);
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }));
        } else if !live {
            self.ticking = None;
        }
    }

    // ---- actions ----

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // While a question waits, the composer holds its answer.
        if self.answering() {
            return self.advance_question(cx);
        }
        // Editing a queued message: Enter saves it (`queue`).
        if self.queue_editing() {
            return self.save_queue_edit(cx);
        }
        self.send_message(window, cx);
        // Sending shows what was held while you typed (`typing_guard`).
        self.release_requests(false, cx);
    }

    /// A chat being loaded (shown at launch, or back after the 5-minute
    /// unload) isn't a new chat: its messages, settings and session aren't
    /// in memory yet, so nothing can go to it until they are.
    fn loading(&self, cx: &App) -> bool {
        self.thread.is_some() && self.record(cx).is_none()
    }

    fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().trim().to_owned();
        if text.is_empty() && !self.has_images() {
            return;
        }
        // Enter before the chat has loaded: it goes once it has (it used to
        // start a new chat and move the message there).
        if self.loading(cx) {
            self.send_when_loaded = true;
            return;
        }
        if let Err(error) = paste::check_length(&text) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        // `/side` or `/btw`: the question goes to a side chat (`side_chats`).
        if let Some(question) =
            side_chats::side_question(&text).map(str::to_owned).filter(|_| self.record(cx).is_some_and(|r| !r.messages.is_empty()))
        {
            return self.start_side_chat(&question, window, cx);
        }
        // While a reply runs, the message goes into it or waits behind it
        // (Settings → Chat, `follow_up`); during the app's own compaction it
        // goes now, past it (`engine::idle`).
        match self.busy_send_action(cx) {
            SendAction::Queue => return self.queue_composer(cx),
            SendAction::Steer => return self.steer_composer(cx),
            SendAction::Send => {}
        }
        // A chat idle past its cache compacts first, unless kept (`meter`).
        if self.compacts_first(cx) {
            return self.compact_then_send(cx);
        }
        let thread = self.draft_thread(cx);
        let (context, images) = match self.take_context(&thread, &text, cx) {
            Ok(taken) => taken,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let files = match self.take_files(&thread, cx) {
            Ok(files) => files,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let client_id = uuid::Uuid::new_v4().to_string();
        let workspace = self.with_proposal_outcome(&thread, self.workspace_state(cx), cx);
        let command = if !files.is_empty() {
            Command::SendFiles { thread, client_id, text, context, workspace, images, files }
        } else if images.is_empty() {
            Command::Send { thread, client_id, text, context, workspace }
        } else {
            Command::SendImages { thread, client_id, text, context, workspace, images }
        };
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
        // The draft and its images' files are done with.
        self.draft_changed(cx);
        self.list.set_follow_mode(FollowMode::Tail);
        self.at_end = true;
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
        // The message being written moves with it.
        self.drafts.carry = true;
        self.open_thread(Some(id.clone()), cx);
        id
    }

    /// D3: a Claude chat's process starts when its composer gains focus or
    /// Claude is chosen, so the first Send has no visible start (about
    /// 250 ms). A new chat is created for it, unstored until its first message.
    pub fn prestart(&mut self, cx: &mut Context<Self>) {
        // A chat still loading isn't a draft: its settings aren't known yet.
        let loading = self.thread.is_some() && self.record(cx).is_none();
        // An agent's chat runs inside its parent's session, never one of its own.
        if self.record(cx).is_some_and(|r| r.meta.subagent_of.is_some()) {
            return;
        }
        if loading || self.settings(cx).provider() != ProviderId::Claude || self.record(cx).is_some_and(|r| r.meta.status.busy()) {
            return;
        }
        let thread = self.draft_thread(cx);
        self.prestarted = Some(Some(thread.clone()));
        self.hub.update(cx, |hub, cx| hub.command(Command::Prestart { thread }, cx));
    }

    /// The dropup chose a model (starting its traits over), changed a
    /// trait, the permissions or sharing, or closed. Focus goes back to the
    /// composer once it has closed.
    fn picked(&mut self, event: &PickerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PickerEvent::Choose(provider, model) => {
                let patch = SettingsPatch {
                    provider: Some(*provider),
                    model: Some(Some(model.clone())),
                    effort: Some(None),
                    fast: Some(None),
                    context_window: Some(None),
                    thinking: Some(None),
                    ..Default::default()
                };
                self.configure(patch, cx);
                model_picker::remember_model(&self.settings(cx));
                self.prestart(cx);
            }
            PickerEvent::Configure(patch) => {
                self.configure(patch.clone(), cx);
                model_picker::remember_model(&self.settings(cx));
            }
            PickerEvent::ShareWorkspace(share) => self.set_share_workspace(*share, cx),
            PickerEvent::Dismiss => {}
        }
        if self.picker.read(cx).is_open() {
            // It draws the chat's new settings.
            self.picker.update(cx, |_, cx| cx.notify());
        } else {
            window.focus(&self.composer.focus_handle(cx), cx);
        }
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

    /// The error the composer shows (for the checks).
    pub fn error_for_test(&self) -> Option<String> {
        self.error.clone()
    }

    /// The marks above messages the app sent, by message id (for the checks).
    pub fn origin_labels_for_test(&self, cx: &App) -> Vec<(String, String)> {
        self.record(cx)
            .map(|r| {
                r.messages
                    .iter()
                    .filter(|m| m.role == Role::User)
                    .filter_map(|m| origin_mark(m).map(|(_, label, _)| (m.id.clone(), label)))
                    .collect()
            })
            .unwrap_or_default()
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
        // A chat still loading keeps its settings: they'd go to the new-chat draft.
        if self.loading(cx) {
            cx.notify();
            return;
        }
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
        // An embedded pane's applet makes its chats (a lesson's, with its tutor).
        if self.embedded {
            cx.emit(ChatEvent::NewChat);
            return;
        }
        self.open_thread(None, cx);
        window.focus(&self.composer.focus_handle(cx), cx);
        // The composer may have had focus already, so no focus event starts Claude.
        self.prestart(cx);
    }

    /// The pane's width as its host lays it out, given before it's drawn (a
    /// popup that grows or shrinks), so the rows' text is laid out at the new
    /// width in the same frame instead of one frame after (the pane measures
    /// itself as it paints, which is a frame late).
    pub fn set_width_hint(&mut self, width: f32, cx: &mut Context<Self>) {
        if width > 0. && (self.width.get() - width).abs() > 0.5 {
            self.width.set(width);
            self.list.remeasure();
            cx.notify();
        }
    }

    /// The chat's own width, beside a docked list.
    pub fn content_width(&self) -> f32 {
        let width = self.width.get();
        if self.chats.docked_open && width >= chat_list::DOCK_WIDTH { width - chat_list::LIST_WIDTH } else { width }
    }

    /// The minimap's turns: each message you sent, and the reply's start.
    fn update_minimap(&mut self, cx: &mut Context<Self>) {
        let items: Vec<minimap::Item> = match self.record(cx) {
            None => Vec::new(),
            Some(record) => {
                let text = |id: &str| record.messages.iter().find(|m| m.id == id).map(|m| chat_model::lifecycle::preview_text(&m.text));
                let mut items = Vec::new();
                for (row, entry) in self.rows.iter().enumerate() {
                    if let Row::User(id) = entry {
                        let user = text(id).filter(|t| !t.is_empty()).unwrap_or_else(|| "Your message".into());
                        let reply = self.rows[row + 1..].iter().take_while(|r| !matches!(r, Row::User(_))).find_map(|r| match r {
                            Row::Assistant(id, 0) => text(id).map(|t| t.chars().take(240).collect::<String>().into()),
                            _ => None,
                        });
                        items.push(minimap::Item { row, user: user.into(), reply });
                    }
                }
                items
            }
        };
        self.minimap.update(cx, |map, cx| map.set_items(items, cx));
    }

    /// The minimap moved the timeline away from its end.
    pub(super) fn left_end(&mut self, cx: &mut Context<Self>) {
        self.at_end = false;
        cx.notify();
    }

    /// Back to the newest row, following it again.
    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.list.set_follow_mode(FollowMode::Tail);
        self.at_end = true;
        cx.notify();
    }

    pub fn at_end(&self) -> bool {
        self.at_end
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    // ---- rendering ----

    /// `message` as the timeline shows it. A reply being written shows only
    /// its finished blocks, released at most every 400 ms (Settings → Chat,
    /// "While a reply is written"; T3 Code's default `paragraph` streaming),
    /// or nothing until it ends (`turn`). The record keeps every token.
    fn shown(&mut self, message: &ChatMessage, cx: &mut Context<Self>) -> ChatMessage {
        use note_model::settings::ResponseStreaming;
        if message.role != Role::Assistant || !message.is_streaming() {
            self.released.remove(&message.id);
            return message.clone();
        }
        let len = match crate::appearance::settings(cx).chat_response_streaming {
            ResponseStreaming::Turn => 0,
            ResponseStreaming::Paragraph => {
                let ready = chat_model::streaming::ready_len(&message.text);
                let now = std::time::Instant::now();
                let interval = Duration::from_millis(chat_model::streaming::RELEASE_INTERVAL_MS);
                match self.released.get(&message.id).copied() {
                    Some((len, _)) if len == ready => len,
                    // Released too recently: held, and shown when due.
                    Some((len, at)) if now.duration_since(at) < interval => {
                        self.wake_at(at + interval, message.id.clone(), cx);
                        len
                    }
                    _ => {
                        self.released.insert(message.id.clone(), (ready, now));
                        ready
                    }
                }
            }
        };
        let mut shown = message.clone();
        shown.text.truncate(len.min(message.text.len()));
        shown
    }

    /// The last reply's shown text and its whole text so far (for checks).
    pub fn shown_reply_for_test(&self, cx: &App) -> Option<(String, String)> {
        let message = self.record(cx)?.messages.iter().rev().find(|m| m.role == Role::Assistant)?.clone();
        let shown = if message.is_streaming() {
            let len = self.released.get(&message.id).map_or(0, |(len, _)| *len);
            message.text[..len.min(message.text.len())].to_owned()
        } else {
            message.text.clone()
        };
        Some((shown, message.text.clone()))
    }

    /// Shows held text once it is due: the reply's rows are measured again.
    fn wake_at(&mut self, at: std::time::Instant, message: String, cx: &mut Context<Self>) {
        if self.release_timer.is_some() {
            return;
        }
        let wait = at.saturating_duration_since(std::time::Instant::now());
        self.release_timer = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.release_timer = None;
                if !this.delta(&message, cx) {
                    this.rebuild(cx);
                }
                cx.notify();
            });
        }));
    }

    fn doc(&mut self, message: &ChatMessage) -> Rc<RefCell<MessageDoc>> {
        // Your citations show as cards above your text (`user_message`), not chips in it.
        let drawn = (message.role == Role::User).then(|| chat_model::context::without_citations(&message.text)).flatten();
        let text = drawn.as_deref().unwrap_or(&message.text);
        let doc = self
            .docs
            .entry(message.id.clone())
            .or_insert_with(|| {
                let mut doc = match message.context.as_ref().filter(|c| !c.is_empty()) {
                    Some(records) => MessageDoc::with_chips(text, super::chips::from_records(records.clone())),
                    None => MessageDoc::chat(text, message.is_streaming()),
                };
                // Settings → Chat, "Wrap code in replies" (T3's `wordWrap`).
                doc.set_wrap_default(self.code_wrap);
                Rc::new(RefCell::new(doc))
            })
            .clone();
        super::perf::timed("update", || doc.borrow_mut().update(text, message.is_streaming()));
        doc
    }

    fn render_row(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = *::ui::colors(cx);
        let Some(row) = self.rows.get(ix).cloned() else { return div().into_any_element() };
        let width = self.content_width();
        let column = lane(width, self.lane_max(cx));
        let mut finished = true;
        let body = match row {
            Row::User(id) => {
                let Some(message) = self.record(cx).and_then(|r| r.messages.iter().find(|m| m.id == id)).cloned() else {
                    return div().into_any_element();
                };
                // A started chat's report, in Learn: a notice with no text (it may give answers away).
                if self.hide_reports
                    && let Some((title, status)) = agent_report(&message.id, &message.text)
                {
                    return div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .py(px(6.))
                        .child(
                            div()
                                .id(SharedString::from(format!("chat-agent-report-{}", message.id)))
                                .max_w(px(column))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .text_color(pal.muted_foreground)
                                .child(::ui::Icon::new("bot").size_px(px(13.)).color(pal.muted_foreground))
                                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(format!("Agent {status}")))
                                .child(div().min_w_0().truncate().child(format!("· {title}")))
                                .tooltip(|window, cx| {
                                    ::ui::Tip::new("Its report went to the tutor. It's hidden here because it can give away answers.")
                                        .build(window, cx)
                                }),
                        )
                        .into_any_element();
                }
                // A message an applet sent (Learn's events): a one-line notice, its full text in a tooltip.
                if let Some((label, summary)) = app_event(&message.text) {
                    let full = message.text.clone();
                    return div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .py(px(6.))
                        .child(
                            div()
                                .id(SharedString::from(format!("chat-app-event-{}", message.id)))
                                .max_w(px(column))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .text_color(pal.muted_foreground)
                                .child(::ui::Icon::new("graduation-cap").size_px(px(13.)).color(pal.muted_foreground))
                                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(label))
                                .when_some(summary, |d, s| d.child(div().min_w_0().truncate().child(format!("· {s}"))))
                                .tooltip(move |window, cx| ::ui::Tip::new(full.clone()).build(window, cx)),
                        )
                        .into_any_element();
                }
                let doc = self.doc(&message);
                self.mark_doc(&message.id, &doc, cx);
                self.draw_diagrams(&doc, cx);
                // A message sent into a running reply says so (T3's intent marker).
                let steer = (message.steer == Some(true)).then(|| {
                    let agent = self.record(cx).map(|r| r.provider().name()).unwrap_or("the agent");
                    div()
                        .id(SharedString::from(format!("chat-steer-{}", message.id)))
                        .mr(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .text_color(pal.muted_foreground)
                        .child(::ui::Icon::new("redo-2").size_px(px(12.)).color(pal.muted_foreground))
                        .child("Steer")
                        .tooltip(move |window, cx| ::ui::Tip::new(format!("Sent into the reply {agent} was writing")).build(window, cx))
                        .into_any_element()
                });
                self.user_message(&message, doc, column, steer, pal, cx)
            }
            Row::Assistant(id, chunk) => {
                let Some(message) = self.record(cx).and_then(|r| r.messages.iter().find(|m| m.id == id)).cloned() else {
                    return div().into_any_element();
                };
                let message = self.shown(&message, cx);
                let doc = self.doc(&message);
                self.mark_doc(&message.id, &doc, cx);
                self.draw_diagrams(&doc, cx);
                let width = px(column - 4.);
                let start = chunk * super::markdown::CHUNK;
                let last = chunk + 1 >= super::markdown::chunks(&message.text);
                let end = if last { usize::MAX } else { start + super::markdown::CHUNK };
                let group = SharedString::from(format!("chat-row-{}", message.id));
                let text = self.reply_body(&message.id, doc, start..end, width, cx);
                finished = !message.is_streaming();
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
            Row::Thinking => self.render_thinking(pal),
            Row::Fold { turn, label, expanded } => self.render_fold(&turn, &label, expanded, pal, cx),
            Row::Compaction(id, _) => self.render_compaction(&id, pal, cx),
            Row::Changes(turn, _) => self.render_changes(&turn, pal, cx),
            Row::Visual { visual, .. } => self.render_visual(&visual, cx),
            Row::Proposal { proposal, .. } => self.render_proposal(&proposal, pal, cx),
            Row::Foot(_) => self.render_foot(pal, cx),
            Row::Divider(id, _) => self.render_divider(&id, pal, cx),
        };
        // The lane's top inset, then `row_gap` under each row; a reply's rows join seamlessly.
        let top = if ix == 0 { 12. } else { 0. };
        let bottom = self.rows.get(ix).map_or(0., |row| row_gap(row, self.rows.get(ix + 1), finished));
        // Vim mode's current message (`timeline_keys`): an accent bar beside it.
        let current = match self.rows.get(ix) {
            Some(Row::User(id) | Row::Assistant(id, _)) => self.timeline_current() == Some(id.as_str()),
            _ => false,
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(px(top))
            .pb(px(bottom))
            .child(
                div().w(px(column)).relative().child(body).when(current, |d| {
                    d.child(div().absolute().left(px(-12.)).top_0().bottom_0().w(px(2.)).rounded(px(1.)).bg(pal.accent))
                }),
            )
            .into_any_element()
    }

    fn render_header(&self, pal: ::ui::Colors, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.record(cx).map(|r| r.meta.title.clone()).unwrap_or_else(|| "New chat".into());
        let note = self.record(cx).and_then(|r| r.meta.note.clone());
        let button = |id: &'static str, icon: &str, tip: &'static str| ::ui::Button::new(id).icon(icon).ghost().small().tooltip(tip);
        let list_tip = if self.chat_list_shown() { "Hide chats" } else { "Show chats" };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .h(px(40.))
            .flex_none()
            .px(px(8.))
            .child(
                button("chat-list", "panel-left", list_tip)
                    .selected(self.chat_list_shown())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_chat_list(cx))),
            )
            // The title opens the chat's menu (T3's header title menu, `chat_actions`).
            .child(self.render_title(title.into(), pal, cx))
            .when_some(note, |d, note| {
                d.child(
                    button("chat-note", "file-text", "Open the conversation note")
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(ChatEvent::OpenNote(note.path.clone())))),
                )
            })
            .child(
                button("chat-details-toggle", "bot", "Agents and related chats")
                    .selected(self.details_open())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_details(cx))),
            )
            .child(
                ::ui::Button::new("chat-new")
                    .icon("message-square-plus")
                    .ghost()
                    .small()
                    .tooltip_with(crate::keymap::tip(::ui::Tip::new("New chat"), "chat::NewChat", cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_chat(window, cx))),
            )
    }

    /// An empty chat in a short pane: the headline over the docked composer.
    fn render_empty(&self, pal: ::ui::Colors, cx: &App) -> impl IntoElement {
        div().flex_1().min_h_0().flex().flex_col().justify_center().child(self.render_headline(pal, cx))
    }

    fn render_provider(&self, cx: &App) -> Option<::ui::Banner> {
        let provider = self.settings(cx).provider();
        model_picker::provider_notice(provider, self.hub.read(cx).service.status(provider), &self.hub, cx)
    }

    /// The first request waiting on the user, in a warning banner on the
    /// composer (T3 Code's approval row): what it is, its command, access or
    /// files, why, and the answers it accepts.
    fn render_approval(
        &self,
        approval: &ChatApproval,
        waiting: usize,
        agent: &str,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> ::ui::Banner {
        let label = match approval.kind {
            ApprovalKind::Command => "Command approval".to_owned(),
            ApprovalKind::App => format!("{agent} wants to use {}", approval.app.clone().unwrap_or_else(|| "an app".into())),
            ApprovalKind::Tool => format!("{agent} wants to: {}", approval.app.clone().unwrap_or_else(|| "use a tool".into())),
            ApprovalKind::Permissions => "Access approval".to_owned(),
            ApprovalKind::Question => format!("{agent} has a question"),
            ApprovalKind::FileChange => match approval.files.as_ref().map(Vec::len) {
                Some(1) => "File change approval".to_owned(),
                Some(n) => format!("Changes to {n} files"),
                None => "File change approval".to_owned(),
            },
        };
        let app_message = approval.app.as_ref().map(|app| format!("Allow {agent} to use {app}?"));
        let message = approval.message.clone().filter(|m| {
            Some(m) != app_message.as_ref()
                && Some(m.as_str()) != approval.app.as_ref().map(|a| format!("Allow Codex to use {a}?")).as_deref()
        });
        let detail = approval.command.as_ref().map(|command| {
            let shown = command
                .strip_prefix("/bin/zsh -lc ")
                .or_else(|| command.strip_prefix("/bin/bash -lc "))
                .or_else(|| command.strip_prefix("/bin/sh -lc "))
                .unwrap_or(command);
            shown.trim_matches(|c| c == '\'' || c == '"').to_owned()
        });
        let mono = |text: String, id: &str| {
            div()
                .id(SharedString::from(format!("{id}-{}", approval.request_id)))
                .w_full()
                .max_h(px(160.))
                .overflow_y_scroll()
                .font_family(::ui::MONO)
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(pal.document_foreground)
                .child(text)
        };
        let mut content = div().flex().flex_col().items_start().gap(px(4.)).w_full().min_w_0().child(
            div()
                .flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .text_style(::ui::Type::Caption)
                .text_color(pal.muted_foreground)
                .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(pal.warning).child(label))
                .when(waiting > 1, |d| d.child(div().ml_auto().flex_none().tabular_nums().child(format!("1/{waiting}")))),
        );
        if let Some(message) = message {
            content = content.child(div().text_color(pal.document_foreground).child(message));
        }
        if let Some(detail) = detail {
            content = content.child(mono(detail, "approval-command"));
        }
        if let Some(permissions) = &approval.permissions {
            content = content.child(mono(permissions.clone(), "approval-permissions"));
        }
        if let Some(files) = &approval.files {
            let mut list = div().flex().flex_col().w_full().font_family(::ui::MONO).text_size(px(12.)).line_height(px(17.));
            for file in files {
                let kind = match file.kind {
                    FileChangeKind::Add => "new",
                    FileChangeKind::Delete => "delete",
                    FileChangeKind::Update => "edit",
                };
                list = list.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .min_w_0()
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(file.path.clone()))
                        .child(div().flex_none().text_color(pal.muted_foreground).font_family(::ui::FONT).child(kind)),
                );
            }
            content = content.child(list);
        }
        if let Some(reason) = &approval.reason {
            content = content.child(div().text_style(::ui::Type::Caption).text_color(pal.muted_foreground).child(reason.clone()));
        }
        // Full access still asked: say why (T3 1f8530ec3's "Why am I being asked this?").
        if self.settings(cx).mode == RuntimeMode::FullAccess && approval.kind != ApprovalKind::Question {
            let why = format!(
                "Full access skips approvals, but {agent} still stops for a few checks of its own that no setting skips, or for an ask rule in its own settings. Check the request and allow it if it’s what you expect."
            );
            content = content.child(
                div()
                    .id(SharedString::from(format!("approval-why-{}", approval.request_id)))
                    .text_style(::ui::Type::Caption)
                    .text_color(pal.muted_foreground)
                    .underline()
                    .child("Why am I being asked this?")
                    .tooltip(move |window, cx| ::ui::Tip::new(why.clone()).build(window, cx)),
            );
        }
        let mut banner = ::ui::Banner::new(SharedString::from(format!("approval-{}", approval.request_id)))
            .tone(::ui::Tone::Warning)
            .spacious()
            .icon(::ui::Icon::new("shield").size_px(px(16.)).color(pal.warning))
            .content(content);
        for (index, choice) in approval.offered().into_iter().enumerate() {
            let request = approval.request_id.clone();
            let id = SharedString::from(format!("approval-{}-{index}", approval.request_id));
            let button = ::ui::Button::new(id)
                .label(choice.label())
                .xsmall()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.respond(request.clone(), choice, cx)));
            banner = banner.action(if choice == ApprovalDecision::Accept { button.primary() } else { button.outline() });
        }
        banner
    }

    /// The permissions menu: the floating material and `ui::MenuRow`s.
    fn render_menu(&self, menu: Menu, cx: &mut Context<Self>) -> AnyElement {
        let mut body = div().flex().flex_col();
        // The permissions (Auto where the CLI has it); ↑↓ mark a row (`keys`).
        let highlight = self.composing.menu_highlight;
        let mut last: Option<String> = None;
        for (index, choice) in self.menu_choices(menu, cx).into_iter().enumerate() {
            if last.as_ref() != Some(&choice.heading) {
                body = body.child(::ui::menu_label(choice.heading.clone(), cx));
                last = Some(choice.heading.clone());
            }
            let patch = choice.patch;
            let row = ::ui::MenuRow::new(choice.id, choice.label)
                .checked(choice.checked)
                .active(highlight == Some(index))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.configure(patch.clone(), cx)));
            body = body.child(match choice.detail {
                Some(detail) => row.description(detail),
                None => row,
            });
        }
        ::ui::Panel::popover().w(px(280.)).child(div().id("chat-menu").max_h(px(352.)).overflow_y_scroll().child(body)).into_any_element()
    }

    fn render_composer(&self, pal: ::ui::Colors, busy: bool, focused: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings(cx);
        let provider = settings.provider();
        let status = self.hub.read(cx).service.status(provider);
        let model = chat_model::models::chosen(&settings, &status.models).cloned();
        let model_label = model.as_ref().map(|m| m.label.clone()).or(settings.model.clone()).unwrap_or_else(|| "Choose model".into());
        let traits = chat_model::models::traits(provider, &settings, model.as_ref());
        let editor_height = f32::from(self.composer.read(cx).content_height()).ceil().clamp(48., 240.);
        let empty = self.composer.read(cx).text().is_empty() && !self.has_images();
        let ready = status.state == ProviderState::Ready;
        let send_button = match self.render_question_actions(cx).or_else(|| self.render_queue_edit_actions(cx)) {
            Some(actions) => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(busy, |d| d.child(self.render_send_buttons(pal, busy, true, ready, cx)))
                .child(actions),
            None => div()
                .flex()
                .items_center()
                .gap(px(2.))
                .children(self.render_compact_choice(pal, cx))
                .children(self.render_limit_indicator(pal, cx))
                .children(self.render_meter(pal, cx))
                .child(self.render_send_buttons(pal, busy, empty, ready, cx)),
        };
        let editor = div()
            .id("chat-composer-editor")
            .h(px(editor_height))
            .child(self.composer.clone())
            .capture_action(cx.listener(|this, _: &crate::editor::view::Enter, window, cx| {
                if this.menu_key(context::MenuKey::Choose, window, cx) {
                    cx.stop_propagation();
                } else if !this.composer.read(cx).menu_open() && this.enter_sends(cx) {
                    // Otherwise a new line: in a code block, or where ⌘↩ sends (`follow_up`).
                    cx.stop_propagation();
                    this.send(window, cx);
                }
            }))
            // ⌘↩: send where it is the send key, else the other follow-up while a reply runs.
            .capture_action(cx.listener(|this, _: &crate::editor::view::InsertBlankLine, window, cx| {
                if this.command_enter(window, cx) {
                    cx.stop_propagation();
                }
            }))
            // A double click on a citation chip edits its comment (`cite`).
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    if event.click_count == 2 {
                        this.edit_cite_at_selection(window, cx);
                    }
                }),
            )
            .capture_action(cx.listener(|this, _: &crate::host::KeepOpen, window, cx| {
                if this.shift_command_enter(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                // A key into the composer is typing (`typing_guard`).
                if !event.keystroke.modifiers.platform && !event.keystroke.modifiers.control {
                    this.guard_typed(cx);
                }
                if this.queue_key(event, cx) {
                    cx.stop_propagation();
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
                .top(px(COMPOSER_INSET))
                .left(px(COMPOSER_INSET))
                .right(px(COMPOSER_INSET))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(14.))
                .text_color(pal.document_muted)
                .child(
                    self.question_placeholder(cx)
                        .map(SharedString::from)
                        .or_else(|| self.placeholder.clone())
                        .unwrap_or_else(|| "Ask about your notes (@ to attach one)".into()),
                )
        });
        let size = self.control_size();
        // T3 Code's raised composer (`ComposerSurface`, 67eebaca2): the
        // surface a step above the page, a faint edge and a lit top rim, a
        // dark contact line; a neutral edge while focused.
        div()
            .relative()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(pal.foreground.opacity(if focused { 0.14 } else { 0.06 }))
            .bg(pal.surface)
            .shadow(vec![::ui::Elevation::rim_flush(pal.foreground, 0.03), ::ui::Elevation::contact(0.05)])
            // Files dragged over it: a hover fill and a primary edge.
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(pal.hover).border_color(pal.primary.opacity(0.7)))
            .child(::ui::measure(self.composer_bounds.clone()))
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
                            // Vim mode's badge and pending keys (`NORMAL d2`).
                            .children(self.composer.read(cx).vim_badge().map(|(badge, pending)| {
                                div().flex().items_center().gap(px(6.)).px(px(4.)).child(badge).when(!pending.is_empty(), |d| {
                                    d.child(div().text_size(px(12.)).font_family(::ui::MONO).text_color(pal.document_muted).child(pending))
                                })
                            }))
                            .child({
                                // One trigger for the model and its effort (T3 67eebaca2).
                                let shown = model_picker::trigger_traits(&traits, crate::appearance::settings(cx).chat_effort_display);
                                let tip = match &shown.detail {
                                    Some(detail) => format!("{model_label} · {detail}"),
                                    None => model_label.clone(),
                                };
                                model_picker::trigger(
                                    provider,
                                    model_label,
                                    &shown,
                                    size,
                                    self.tight_composer(),
                                    self.picker.read(cx).is_open(),
                                    cx,
                                )
                                .tooltip_with(crate::keymap::tip(::ui::Tip::new(tip), "chat::ToggleModelPicker", cx))
                                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                    if ::ui::press::reopens_click("chat-model-picker", event) {
                                        return;
                                    }
                                    this.toggle_picker(window, cx)
                                }))
                            })
                            .children(self.permission_chip(pal, cx))
                            // Very narrow panes: permissions behind ⋯ (T3's compact controls menu).
                            .when(self.tight_composer(), |d| {
                                d.child(
                                    ::ui::ComposerControl::new("chat-composer-more")
                                        .with_size(size)
                                        .icon("ellipsis")
                                        .open(self.menu == Some(Menu::Permissions))
                                        .tooltip_with(crate::keymap::tip(::ui::Tip::new("Permissions"), "chat::OpenPermissionsMenu", cx))
                                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                                            if ::ui::press::reopens_click("chat-menu", event) {
                                                return;
                                            }
                                            this.open_menu(Menu::Permissions, cx)
                                        })),
                                )
                            }),
                    )
                    .child(send_button),
            )
    }

    /// The lane's widest (Settings → Chat, "Chat width").
    pub(super) fn lane_max(&self, cx: &App) -> f32 {
        crate::appearance::settings(cx).chat_width.max()
    }

    /// The composer controls' size: T3's `xs` (24 px) in panes under 480 px.
    pub(super) fn control_size(&self) -> ::ui::Size {
        if self.content_width() < 480. { ::ui::Size::Sm } else { ::ui::Size::Md }
    }

    /// Under 400 px the model and permission controls show their icons only.
    pub(super) fn tight_composer(&self) -> bool {
        self.content_width() < 400.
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
        let pal = *::ui::colors(cx);
        if self.lane_max(cx) != self.lane_seen {
            self.lane_seen = self.lane_max(cx);
            self.list.remeasure();
        }
        let record = self.record(cx).cloned();
        // The app's own compaction leaves the composer as it is: Send goes past it.
        let busy = record.as_ref().is_some_and(|r| r.meta.status.busy()) && !self.quiet_compaction(cx);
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
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(::ui::measure(self.timeline_bounds.clone()))
                .child(list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx))).size_full())
                .child(self.find_reveal_canvas())
                // The minimap, in the timeline's left gutter: laid out with the timeline, so it
                // moves in the same frame when the pane or the chat list changes size.
                .child(div().absolute().left_0().top_0().bottom_0().child(self.minimap.clone()))
                // Edges that fade into the page under the header and above the
                // composer (T3's `topbar-scroll-fade`): drawn once, no per-frame work.
                .child(div().absolute().top_0().left_0().right_0().h(px(16.)).bg(linear_gradient(
                    180.,
                    linear_color_stop(pal.document, 0.),
                    linear_color_stop(pal.document.opacity(0.), 1.),
                )))
                .child(div().absolute().bottom_0().left_0().right_0().h(px(12.)).bg(linear_gradient(
                    180.,
                    linear_color_stop(pal.document.opacity(0.), 0.),
                    linear_color_stop(pal.document, 1.),
                )))
                // Files dragged over the timeline (`hero`).
                .child(self.drop_target("chat-drop-target", pal, cx))
                .into_any_element()
        } else if loading {
            div().flex_1().into_any_element()
        } else if self.hero_centred() {
            // The headline sits over the centred composer (`hero`).
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .justify_end()
                .child(self.render_headline(pal, cx))
                .child(self.drop_target("chat-drop-target-above", pal, cx))
                .into_any_element()
        } else {
            self.render_empty(pal, cx).into_any_element()
        };
        let hero = !loading && record.as_ref().is_none_or(|r| r.messages.is_empty()) && self.hero_centred();
        self.track_hero(hero);
        let agent = record.as_ref().map(|r| r.provider().name()).unwrap_or("Codex");
        // Requests that came while you typed wait for you to stop (`typing_guard`).
        let approvals: Vec<ChatApproval> = self
            .thread
            .as_ref()
            .and_then(|id| self.hub.read(cx).service.engine().thread(id))
            .map(|t| t.approvals.iter().filter(|a| !self.request_held(&a.request_id)).cloned().collect())
            .unwrap_or_default();
        let mut bottom = div().relative().flex_none().px(px(gutter(self.content_width()))).pb(px(12.)).flex().justify_center();
        let mut shell = div().relative().w_full().max_w(px(self.lane_max(cx).min(100_000.)));
        // A drag of a queued message that ended elsewhere leaves no marks.
        if !cx.has_active_drag() && (self.queue_view.drop.is_some() || self.queue_view.dragging.is_some()) {
            self.queue_view.drop = None;
            self.queue_view.dragging = None;
        }
        // The banners on the composer, top down; each after the first squares off under the one before.
        let mut banners: Vec<::ui::Banner> = Vec::new();
        // The provider's state first (not installed, signed out, checking).
        banners.extend(self.render_provider(cx));
        banners.extend(self.render_undo(pal, cx));
        banners.extend(self.render_side_banner(pal, cx));
        banners.extend(self.render_usage_banner(pal, cx));
        banners.extend(self.render_limit_banner(pal, cx));
        banners.extend(self.render_closed_banner(pal, cx));
        // Background work and the queue are at the timeline's end (`status`).
        banners.extend(self.render_rewind_card(pal, cx));
        banners.extend(self.render_tab_request(agent, pal, cx));
        banners.extend(self.render_chat_ask(agent, pal, cx));
        // A chat this one started waits on an approval (`delegates`).
        banners.extend(self.render_child_approval(pal, cx));
        // One request at a time, as T3 shows them: an approval, else a question.
        if let Some(approval) = approvals.first().filter(|a| a.kind != ApprovalKind::Question || self.pending_question(cx).is_none()) {
            // On its step's row when it has one (`approvals`), with a pointer here.
            match self.approval_row(approval).filter(|_| approval.kind != ApprovalKind::Question) {
                Some(row) => banners.push(self.approval_pointer(approval, row, approvals.len(), agent, pal, cx)),
                None => banners.push(self.render_approval(approval, approvals.len(), agent, pal, cx)),
            }
        } else if let Some(question) = self.render_question(cx) {
            banners.push(question);
        }
        // An error closest to the composer (T3's error banner), until dismissed.
        let error = self
            .error
            .clone()
            .or_else(|| record.as_ref().and_then(|r| r.meta.error.clone()).filter(|_| !busy && !self.limit_banner_shown(cx)))
            .filter(|e| self.error_dismissed.as_ref() != Some(e));
        if let Some(error) = error {
            let shown = error.clone();
            banners.push(
                ::ui::Banner::new("chat-error")
                    .tone(::ui::Tone::Danger)
                    .icon(::ui::Icon::new("circle-alert").size_px(px(12.)).color(pal.danger))
                    .content(div().py(px(3.)).min_w_0().text_color(pal.foreground).child(shown))
                    .on_dismiss(
                        "Dismiss",
                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.error = None;
                            this.error_dismissed = Some(error.clone());
                            cx.notify();
                        }),
                    ),
            );
        }
        for (index, banner) in banners.into_iter().enumerate() {
            shell = shell.child(banner.stacked(index > 0));
        }
        let focused = self.composer.focus_handle(cx).is_focused(window);
        // An inactive window gets no focus events (hidden runs, or focus moved
        // while the app was in the background): a focused composer is enough,
        // once per chat.
        if focused && self.prestarted.as_ref() != Some(&self.thread) && !loading && self.settings(cx).provider() == ProviderId::Claude {
            self.prestarted = Some(self.thread.clone());
            cx.defer_in(window, |this, _, cx| this.prestart(cx));
        }
        // An agent's chat is read only: its bar takes the composer's place.
        shell = match self.render_subagent_bar(pal, cx) {
            Some(bar) => shell.child(bar),
            None => shell.child(self.render_composer(pal, busy, focused, cx)),
        };
        if let Some(menu) = self.menu {
            use ::ui::press::PressOutside as _;
            let close = cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.menu = None;
                cx.notify();
            });
            shell = shell.child(
                div()
                    .id("chat-menu-anchor")
                    .absolute()
                    .bottom(px(64.))
                    .left(px(4.))
                    .close_on_press_outside("chat-menu", move |event, window, cx| close(event, window, cx))
                    .child(self.render_menu(menu, cx)),
            );
        }
        if self.picker.read(cx).is_open() {
            // Above the composer (the shell's last child), 6 px clear of it, as
            // T3's dropup sits; where the room above is short (an empty
            // chat's centred composer) it slides down over the composer.
            let composer = self.composer_bounds.get();
            let room = f32::from(composer.bottom() - self.bounds.get().top()) - 8. - self.picker.read(cx).height();
            let above = (f32::from(composer.size.height) + 6.).min(room).max(0.);
            shell = shell.child(div().absolute().bottom(px(above)).left(px(4.)).child(self.picker.clone()));
        }
        if let Some(popover) = self.render_meter_popover(pal, cx) {
            shell = shell.child(div().absolute().bottom(px(64.)).right(px(4.)).child(popover));
        }
        bottom = bottom.child(shell);
        // T3's ScrollToEndButton, over the timeline's foot. It belongs to the
        // composer's area: the list draws above anything placed beside it.
        if !self.at_end && record.as_ref().is_some_and(|r| !r.messages.is_empty()) {
            // What waits at the end, out of view (T3: "Scroll to end · 2 queued").
            let summary = self.foot_summary(cx);
            bottom = bottom.child(
                div().absolute().top(px(-34.)).left_0().right_0().flex().justify_center().child(
                    ::ui::floating_surface(&pal).rounded_full().p(px(1.)).child(
                        ::ui::Button::new("chat-scroll-to-end")
                            .trailing_icon("chevron-down")
                            .label(match summary {
                                Some(summary) => format!("Scroll to end · {summary}"),
                                None => "Scroll to end".to_owned(),
                            })
                            .ghost()
                            .xsmall()
                            .rounded_full()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.scroll_to_end(cx))),
                    ),
                ),
            );
        }
        let docked = self.chats.docked_open && self.width.get() >= chat_list::DOCK_WIDTH;
        let drawer = self.chats.drawer_open && !docked && self.width.get() < chat_list::DOCK_WIDTH;
        let main = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.render_header(pal, cx))
            .child(timeline)
            .child(bottom)
            .when(hero, |d| d.child(self.hero_spacer(pal, cx)))
            .children(self.hero_closing());
        // The details card, at the top right over the timeline (T3's right card).
        // Below find's bar when it shows (T3 keeps the bar's height free).
        let card_top = if self.find_open() { 46. + 44. } else { 46. };
        let main = match self.render_details_card(pal, cx) {
            Some(card) => main.child(div().absolute().top(px(card_top)).right(px(12.)).child(card)),
            None => main,
        };
        let main = main.children(self.render_find_bar());
        let mut root = div()
            .id("chat-pane")
            .key_context("ChatPane")
            .track_focus(&self.focus_handle)
            // Vim mode: `i` or `a` from the chat back into the composer.
            .on_action(cx.listener(|this, _: &crate::vim_layer::EnterText, window, cx| {
                let focus = this.composer.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }))
            .on_action(cx.listener(Self::copy_selection))
            .on_action(cx.listener(|this, _: &find_bar::FindInChat, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &find_bar::FindNextInChat, _, cx| this.find_step(1, cx)))
            .on_action(cx.listener(|this, _: &find_bar::FindPreviousInChat, _, cx| this.find_step(-1, cx)))
            // The composer's own ⌘F and ⌘G find in the chat instead.
            .capture_action(cx.listener(|this, _: &crate::editor::view::OpenSearch, window, cx| {
                cx.stop_propagation();
                this.open_find(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::FindNext, _, cx| {
                if this.find_open() {
                    cx.stop_propagation();
                    this.find_step(1, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::editor::view::FindPrevious, _, cx| {
                if this.find_open() {
                    cx.stop_propagation();
                    this.find_step(-1, cx);
                }
            }))
            .on_key_down(cx.listener(Self::question_key))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.chats.drawer_open {
                    this.chats.drawer_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| this.press_elsewhere(cx)))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.select_move(event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, cx| this.select_up(event, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .bg(pal.document)
            .text_color(pal.document_foreground)
            .font_family(::ui::FONT)
            .child(measure);
        root = self.key_listeners(root, cx);
        root = self.timeline_listeners(root, cx);
        if docked {
            root = root.child(self.render_chat_list(pal, window, cx));
        }
        root = root.child(main);
        // The minimap shows without hovering when the timeline's gutter has room.
        {
            let width = self.content_width();
            let column = lane(width, self.lane_max(cx));
            let persistent = (width - column) / 2. >= minimap::PERSISTENT_GUTTER;
            if self.minimap.read(cx).persistent != persistent {
                self.minimap.update(cx, |map, cx| {
                    map.persistent = persistent;
                    cx.notify();
                });
            }
        }
        root = root.children(self.render_quote_button(cx));
        // A citation's comment, under the cited passage (`cite`).
        root = root.children(self.render_cite_popover(pal, cx));
        root = root.children(self.render_chat_actions(cx));
        root = root.children(self.render_stash_menu(cx));
        // A message to go to, once its chat's rows exist (`reveal`).
        if self.reveal_due(cx) {
            cx.defer_in(window, |this, window, cx| this.apply_reveal(window, cx));
        }
        if drawer {
            // Narrow panes: the list as a drawer over the chat, the rest dimmed.
            root = root
                .child(div().id("chat-list-backdrop").absolute().inset_0().bg(pal.backdrop()).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.chats.drawer_open = false;
                        cx.notify();
                    }),
                ))
                .child(div().absolute().top_0().bottom_0().left_0().occlude().shadow_lg().child(self.render_chat_list(pal, window, cx)));
        }
        let _ = window;
        root
    }
}
