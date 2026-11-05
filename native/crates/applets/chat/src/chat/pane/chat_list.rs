//! The chat list (docs/ai-chat.md, "The chat list"; T3 Code's sidebar at
//! upstream 3b95e7831, its metrics, colours and motion): docked on the left
//! of a chat pane 760 px or wider (the header's panel button hides or shows
//! it, remembered per pane), a drawer over the chat in narrower ones.
//!
//! - **Rows** (`SidebarThreadRow`): pinned and active chats are 78 px cards:
//!   a meta line (the agent's mark and name, a pin, and the status or time),
//!   the title, and the latest message. Settled chats are 36 px rows on the
//!   Settled shelf, whose header ("Settled (21)", a rule and a chevron) sits
//!   at the foot of the list. Hovering a card puts Settle where its status
//!   was; hovering a settled row, Un-settle. A right click: Pin, Settle,
//!   Rename…, Regenerate title and Delete chat; a double click renames in
//!   place.
//! - **Dragging** (dnd-kit's sortable list): pressing a chat and moving it
//!   6 px lifts it. The row then follows the pointer, and the others slide
//!   (250 ms) to open a slot where it would land. Labels for Pinned and
//!   Chats appear between the sections while it moves. Dropped, it glides
//!   into the slot: a new place within its section (`chat-order.json`),
//!   pinned when dropped among the pinned chats, unpinned below them,
//!   settled on the Settled shelf, brought back off it. The lifted row says
//!   which (Pin, Unpin, Settle, Un-settle).
//! - **Motion** (`Sidebar.motion`): every row slides from where it was drawn
//!   to where it now belongs, so pinning, settling and new chats move
//!   rather than jump.

use super::*;
use ::ui::menu::{ContextMenuExt as _, PopupMenuItem};
use chat_model::lifecycle::{self, DropVerb, OrganizeAction, Section};
use std::time::Instant;

/// Panes this wide or wider dock the list.
pub const DOCK_WIDTH: f32 = 760.;
/// T3's sidebar width (16rem).
pub const LIST_WIDTH: f32 = 256.;

// T3's metrics, in px: 8 px group insets; 78 px cards in a 2 px band, rows
// 1 px apart; 36 px slim rows and placeholders; a 32 px shelf header; 24 px
// drag labels; a 6 px drag distance; dnd-kit's 250 ms sort transition.
const INSET: f32 = 8.;
const CARD: f32 = 78.;
const BAND: f32 = 2.;
const GAP: f32 = 1.;
const SLIM: f32 = 36.;
const SHELF: f32 = 32.;
const LABEL: f32 = 24.;
const HINT: f32 = 36.;
const DRAG_DISTANCE: f32 = 6.;
const SLIDE: Duration = Duration::from_millis(250);

pub(super) struct ChatList {
    /// Docked: shown (pane state `chatListOpen`). Narrow: the drawer is open.
    pub docked_open: bool,
    pub drawer_open: bool,
    search: Entity<::ui::TextInput>,
    query: String,
    settled_open: bool,
    renaming: Option<(String, Entity<::ui::TextInput>)>,
    /// When each chat was last looked at on this device (for Done).
    visited: HashMap<String, Millis>,
    /// Commands for chats still loading, run once they're in memory.
    pending: Vec<(String, Command)>,
    ticking: Option<Task<()>>,
    /// The order you dragged chats into (`<chat store>/chat-order.json`).
    order: lifecycle::ListOrder,
    drag: Option<ListDrag>,
    /// A press on a row, which a drag starts from.
    press: Option<(String, Point<Pixels>)>,
    hovered: Option<String>,
    /// Where each entry was drawn last (content y), and the slides under way.
    shown: HashMap<String, f32>,
    slides: HashMap<String, Slide>,
    scroll: ScrollHandle,
    /// The list's viewport, as last drawn.
    viewport: Rc<Cell<Bounds<Pixels>>>,
    /// Where each row was last drawn (the checks drag them with real mouse events).
    rows: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
}

/// A chat being dragged in the list.
#[derive(Clone, Debug)]
pub(super) struct ChatDrag {
    id: String,
}

/// The dragged row moves within the list itself; nothing follows the pointer.
struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A drag under way.
#[derive(Clone, Debug)]
struct ListDrag {
    id: String,
    /// The press, in window coordinates.
    origin: Point<Pixels>,
    /// The pointer's distance below the row's top when it lifted.
    grab: f32,
    /// The pointer (window y), as last seen.
    pointer: f32,
    /// Past the 6 px that make a press a drag.
    moved: bool,
    target: Option<(Section, usize)>,
    /// Released: gliding into its slot since then.
    dropped: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
struct Slide {
    from: f32,
    to: f32,
    start: Instant,
}

/// dnd-kit's `ease`, near enough: cubic ease-out.
fn ease(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

fn visited_file() -> PathBuf {
    super::super::store_root().join("chat-visited.json")
}

fn order_file() -> PathBuf {
    super::super::store_root().join("chat-order.json")
}

impl ChatList {
    pub fn new(state: &Map<String, Value>, window: &mut Window, cx: &mut Context<ChatPane>) -> ChatList {
        let pane = cx.entity().downgrade();
        let search = cx.new(|cx| {
            ::ui::TextInput::sized("Search", "", 14., window, cx, move |text, _, cx| {
                let _ = pane.update(cx, |this, cx| {
                    this.chats.query = text;
                    cx.notify();
                });
            })
        });
        let visited = std::fs::read(visited_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        ChatList {
            docked_open: state.get("chatListOpen").and_then(Value::as_bool).unwrap_or(true),
            drawer_open: false,
            search,
            query: String::new(),
            settled_open: false,
            renaming: None,
            visited,
            pending: Vec::new(),
            ticking: None,
            order: std::fs::read(order_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
            drag: None,
            press: None,
            hovered: None,
            shown: HashMap::new(),
            slides: HashMap::new(),
            scroll: ScrollHandle::new(),
            viewport: Default::default(),
            rows: Default::default(),
        }
    }

    /// `y` for entry `key` now: where it was drawn sliding to where it
    /// belongs. `true` while it moves.
    fn place(&mut self, key: &str, to: f32, now: Instant) -> (f32, bool) {
        let Some(&shown) = self.shown.get(key) else {
            self.shown.insert(key.to_owned(), to);
            return (to, false);
        };
        let slide = match self.slides.get(key).copied().filter(|s| s.to == to) {
            Some(slide) => slide,
            None if (shown - to).abs() < 0.5 => {
                self.slides.remove(key);
                self.shown.insert(key.to_owned(), to);
                return (to, false);
            }
            None => {
                let slide = Slide { from: shown, to, start: now };
                self.slides.insert(key.to_owned(), slide);
                slide
            }
        };
        let t = now.duration_since(slide.start).as_secs_f32() / SLIDE.as_secs_f32();
        let y = slide.from + (slide.to - slide.from) * ease(t);
        if t >= 1. {
            self.slides.remove(key);
        }
        self.shown.insert(key.to_owned(), y);
        (y, t < 1.)
    }
}

/// A row's status in place of its time (T3's thread status).
fn status(summary: &ThreadSummary, visited: Option<Millis>, shown: bool, now: Millis) -> Option<(String, ::ui::Tone)> {
    if summary.waiting {
        return Some(("Approval".into(), ::ui::Tone::Warning));
    }
    if summary.status.busy() {
        let since = summary.running_since.unwrap_or(now);
        return Some((format!("Working {}", chat_model::timeline::format_duration(now - since)), ::ui::Tone::Accent));
    }
    if summary.status == ThreadStatus::Error {
        return Some(("Failed".into(), ::ui::Tone::Danger));
    }
    // The reply ended but agents or commands run on (T3's Waiting).
    if summary.background > 0 || summary.agents_running > 0 {
        return Some(("Waiting".into(), ::ui::Tone::Neutral));
    }
    // Only chats looked at here before: imported or never-opened ones aren't news.
    let done = summary.completed_at.is_some_and(|at| !shown && visited.is_some_and(|v| v < at));
    done.then(|| ("Done".into(), ::ui::Tone::Success))
}

/// A started or scheduled chat's marks on its card's first line, each with
/// a tooltip naming where it came from.
fn origin_marks(summary: &ThreadSummary, pal: ::ui::Colors) -> Vec<AnyElement> {
    let Some(origin) = &summary.origin else { return Vec::new() };
    let mut marks = Vec::new();
    if let Some(schedule) = &origin.schedule {
        let tip = format!("Scheduled: “{schedule}”");
        marks.push(div().id(SharedString::from(format!("chat-list-scheduled-{}", summary.id))).flex_none().child(::ui::Icon::new("calendar-clock").size_px(px(12.)).color(pal.muted_foreground)).tooltip(move |window, cx| ::ui::Tip::new(tip.clone()).build(window, cx)).into_any_element());
    }
    if origin.parent.is_some() {
        marks.push(div().id(SharedString::from(format!("chat-list-started-{}", summary.id))).flex_none().child(::ui::Icon::new("corner-down-right").size_px(px(12.)).color(pal.muted_foreground)).tooltip(|window, cx| ::ui::Tip::new("Started by another chat's agent").build(window, cx)).into_any_element());
    }
    marks
}

/// The chats the list shows: agents' chats open from their parents instead.
fn listed(summaries: &[ThreadSummary]) -> Vec<ThreadSummary> {
    summaries.iter().filter(|s| s.parent.is_none()).cloned().collect()
}

/// One entry of the list's layout.
#[derive(Clone)]
enum Entry {
    /// A pinned or active chat.
    Card(ThreadSummary, Section),
    Slim(ThreadSummary),
    /// A section's label while a chat is dragged (T3's drag boundary).
    Label(Section),
    /// Where a dragged chat can land in an empty section.
    Hint(Section),
    /// The Settled shelf's header.
    Shelf(usize, bool),
    /// The room a drop would fill.
    Slot,
}

impl Entry {
    fn key(&self) -> String {
        match self {
            Entry::Card(s, _) | Entry::Slim(s) => format!("row:{}", s.id),
            Entry::Label(section) => format!("label:{section:?}"),
            Entry::Hint(section) => format!("hint:{section:?}"),
            Entry::Shelf(..) => "shelf".into(),
            Entry::Slot => "slot".into(),
        }
    }

    fn height(&self, slot: f32) -> f32 {
        match self {
            Entry::Card(..) => CARD + 2. * BAND,
            Entry::Slim(_) => SLIM,
            Entry::Label(_) => LABEL,
            Entry::Hint(_) => HINT + 2. * BAND,
            Entry::Shelf(..) => SHELF,
            Entry::Slot => slot,
        }
    }
}

/// The list laid out: each entry with its top, and the content's height.
/// The Settled shelf sits at the foot when there's room (T3's `mt-auto`).
fn lay_out(entries: Vec<Entry>, slot: f32, viewport: f32) -> (Vec<(Entry, f32)>, f32) {
    let shelf = entries.iter().position(|e| matches!(e, Entry::Shelf(..))).unwrap_or(entries.len());
    let (top, bottom) = entries.split_at(shelf);
    let mut y = 0.;
    let mut placed = Vec::new();
    for entry in top {
        placed.push((entry.clone(), y));
        y += entry.height(slot) + GAP;
    }
    if !bottom.is_empty() {
        let block: f32 = bottom.iter().map(|e| e.height(slot) + GAP).sum();
        y = f32::max(y, viewport - INSET - block);
        for entry in bottom {
            placed.push((entry.clone(), y));
            y += entry.height(slot) + GAP;
        }
    }
    (placed, y + INSET)
}

impl ChatPane {
    /// Whether the pane is wide enough to dock the list.
    fn docks(&self) -> bool {
        self.width.get() >= DOCK_WIDTH
    }

    /// The chats the list shows: the space's, or the embedding applet's scope.
    fn listed_chats(&self, cx: &App) -> Vec<ThreadSummary> {
        let mut list = listed(&self.hub.read(cx).service.summaries());
        if let Some(scope) = &self.scope {
            list.retain(|s| scope.contains(&s.id));
        }
        list
    }

    /// Verification runs: the chats the list holds, by id.
    pub fn listed_ids_for_test(&self, cx: &App) -> Vec<String> {
        self.listed_chats(cx).into_iter().map(|s| s.id).collect()
    }

    /// Narrows the list to `chats` (an embedding applet's, such as a lesson's).
    pub fn set_scope(&mut self, chats: Vec<String>, cx: &mut Context<Self>) {
        if self.scope.as_ref() != Some(&chats) {
            self.scope = Some(chats);
            cx.notify();
        }
    }

    pub fn chat_list_shown(&self) -> bool {
        if self.docks() { self.chats.docked_open } else { self.chats.drawer_open }
    }

    /// The sections as shown: Pinned and the active chats in the order
    /// you dragged them into.
    fn chat_groups(&self, cx: &App) -> lifecycle::Groups {
        lifecycle::group_threads_ordered(&self.listed_chats(cx), now_ms(), &self.chats.query, &self.chats.order)
    }

    /// The chats in the list's order: pinned, the rest, then the Settled
    /// shelf's while it is open or searched (the chat keys, `keys`).
    pub(super) fn visible_chat_ids(&self, cx: &App) -> Vec<String> {
        let groups = self.chat_groups(cx);
        let settled = self.chats.settled_open || !self.chats.query.trim().is_empty();
        groups.pinned.iter().chain(&groups.active).chain(groups.settled.iter().filter(|_| settled)).map(|s| s.id.clone()).collect()
    }

    /// The list's sections as titles, and the statuses shown (for the checks).
    pub fn chat_list_for_test(&self, cx: &App) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
        let now = now_ms();
        let groups = self.chat_groups(cx);
        let titles = |list: &[ThreadSummary]| list.iter().map(|s| s.title.clone()).collect::<Vec<_>>();
        let statuses = groups.pinned.iter().chain(&groups.active).filter_map(|s| status(s, self.chats.visited.get(&s.id).copied(), self.thread.as_deref() == Some(s.id.as_str()), now).map(|(label, _)| format!("{}: {label}", s.title))).collect();
        (titles(&groups.pinned), titles(&groups.active), titles(&groups.settled), statuses)
    }

    /// Where chat `id`'s row was last drawn (for the checks).
    pub fn chat_row_bounds(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.chats.rows.borrow().get(id).copied()
    }

    /// The chat a drag lifted and where it would land (for the checks).
    pub fn chat_drag_for_test(&self) -> Option<(String, Option<(Section, usize)>)> {
        self.chats.drag.as_ref().filter(|d| d.moved).map(|d| (d.id.clone(), d.target))
    }

    /// Whether rows are still sliding or a drag is under way (for the checks).
    pub fn chat_list_moving(&self) -> bool {
        !self.chats.slides.is_empty() || self.chats.drag.is_some()
    }

    /// The header's panel button.
    pub fn toggle_chat_list(&mut self, cx: &mut Context<Self>) {
        if self.docks() {
            self.chats.docked_open = !self.chats.docked_open;
            let mut state = Map::new();
            state.insert("chatListOpen".into(), if self.chats.docked_open { Value::Null } else { Value::Bool(false) });
            cx.emit(ChatEvent::State(state));
        } else {
            self.chats.drawer_open = !self.chats.drawer_open;
        }
        cx.notify();
    }

    /// This chat was looked at now (Done clears).
    pub(super) fn mark_visited(&mut self, _: &mut Context<Self>) {
        let Some(id) = self.thread.clone() else { return };
        self.chats.visited.insert(id, now_ms());
        let file = visited_file();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(file, serde_json::to_vec(&self.chats.visited).unwrap_or_default());
    }

    /// A chat chosen in the list; the drawer closes.
    fn choose_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.chats.drawer_open = false;
        self.open_thread(Some(id), cx);
        self.focus(window, cx);
    }

    /// Runs `command` on chat `id`, loading it first if needed (the engine
    /// only acts on chats in memory).
    fn list_command(&mut self, id: &str, command: Command, cx: &mut Context<Self>) {
        let loaded = self.hub.read(cx).service.engine().thread(id).is_some();
        if loaded {
            let update = self.hub.update(cx, |hub, cx| hub.command(command, cx));
            self.error = update.errors.last().cloned();
        } else {
            self.chats.pending.push((id.to_owned(), command));
            self.hub.update(cx, |hub, _| hub.service.load(id));
        }
        cx.notify();
    }

    /// Chats that finished loading take the commands waiting for them.
    pub(super) fn run_pending(&mut self, cx: &mut Context<Self>) {
        let ready: Vec<(String, Command)> = {
            let engine = self.hub.read(cx).service.engine();
            let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.chats.pending).into_iter().partition(|(id, _)| engine.thread(id).is_some());
            self.chats.pending = waiting;
            ready
        };
        for (_, command) in ready {
            self.hub.update(cx, |hub, cx| hub.command(command, cx));
        }
    }

    pub fn organize_chat(&mut self, id: &str, action: OrganizeAction, cx: &mut Context<Self>) {
        self.list_command(id, Command::Organize { thread: id.to_owned(), action }, cx);
    }

    pub fn rename_chat(&mut self, id: &str, title: &str, cx: &mut Context<Self>) {
        let title = title.trim();
        if !title.is_empty() {
            self.list_command(id, Command::Rename { thread: id.to_owned(), title: title.to_owned() }, cx);
        }
    }

    /// Delete chat, after asking; its conversation note stays.
    fn delete_chat(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.entity().downgrade();
        let question = ::ui::Confirm::new("chat-delete", format!("Delete “{title}”?")).description("The chat leaves the list. Its conversation note stays in the vault.").confirm("Delete chat").danger();
        ::ui::confirm(window, cx, question, move |_, cx| {
            let id = id.clone();
            let _ = pane.update(cx, |this, cx| this.list_command(&id.clone(), Command::Delete { thread: id }, cx));
        });
    }

    /// Rename in place: the title becomes a field; Enter keeps it, Escape doesn't.
    fn start_rename(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| ::ui::TextInput::sized("Chat name", &title, 14., window, cx, |_, _, _| {}));
        let pane = cx.entity().downgrade();
        let target = id.clone();
        let field = input.clone();
        input.update(cx, |input, _| {
            input.on_key(move |key, _, cx| match key {
                ::ui::InputKey::Enter { .. } => {
                    let text = field.read(cx).text(cx);
                    let target = target.clone();
                    let _ = pane.update(cx, |this, cx| {
                        this.chats.renaming = None;
                        this.rename_chat(&target, &text, cx);
                    });
                    true
                }
                ::ui::InputKey::Escape => {
                    let _ = pane.update(cx, |this, cx| {
                        this.chats.renaming = None;
                        cx.notify();
                    });
                    true
                }
                _ => false,
            });
        });
        ::ui::focus_input(&input, window, cx);
        self.chats.renaming = Some((id, input));
        cx.notify();
    }

    /// Working chats count up while the list shows them.
    fn tick_chat_list(&mut self, any_working: bool, cx: &mut Context<Self>) {
        if !any_working {
            self.chats.ticking = None;
            return;
        }
        if self.chats.ticking.is_none() {
            self.chats.ticking = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    /// Drops `id` at `index` of section `to` (counted without it): the
    /// section change it means (Pin, Unpin, Settle, Un-settle) and the new order.
    pub fn drop_chat(&mut self, id: &str, to: Section, index: usize, cx: &mut Context<Self>) {
        let groups = self.chat_groups(cx);
        let find = |list: &[ThreadSummary]| list.iter().find(|s| s.id == id).cloned();
        let (from, summary) = match (find(&groups.pinned), find(&groups.active), find(&groups.settled)) {
            (Some(s), _, _) => (Section::Pinned, s),
            (_, Some(s), _) => (Section::Active, s),
            (_, _, Some(s)) => (Section::Settled, s),
            _ => return,
        };
        for action in lifecycle::drop_actions(from, to, summary.lifecycle.pinned_at.is_some()) {
            self.organize_chat(id, action, cx);
        }
        let ids = |list: &[ThreadSummary]| list.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let order = &mut self.chats.order;
        order.pinned.retain(|o| o != id);
        order.active.retain(|o| o != id);
        match to {
            Section::Pinned => order.pinned = lifecycle::reordered(&ids(&groups.pinned), id, index),
            Section::Active => order.active = lifecycle::reordered(&ids(&groups.active), id, index),
            Section::Settled => {}
        }
        let file = order_file();
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
        let _ = std::fs::write(file, serde_json::to_vec_pretty(&self.chats.order).unwrap_or_default());
        cx.notify();
    }

    /// The list's entries: Pinned, then the active chats, then the shelf.
    /// While a chat is dragged it leaves its place, the section labels show,
    /// and (with `slot`) the room it would fill opens at its target.
    fn entries(&self, groups: &lifecycle::Groups, slot: bool) -> Vec<Entry> {
        let drag = self.chats.drag.as_ref().filter(|d| d.moved);
        let dragging = drag.is_some();
        let without = |list: &[ThreadSummary]| list.iter().filter(|s| drag.is_none_or(|d| d.id != s.id)).cloned().collect::<Vec<_>>();
        let target = drag.and_then(|d| d.target).filter(|_| slot);
        let mut entries = Vec::new();
        let section = |entries: &mut Vec<Entry>, which: Section, list: Vec<ThreadSummary>| {
            if dragging {
                entries.push(Entry::Label(which));
            }
            if list.is_empty() && dragging {
                entries.push(if target.is_some_and(|(s, _)| s == which) { Entry::Slot } else { Entry::Hint(which) });
                return;
            }
            let count = list.len();
            for (index, summary) in list.into_iter().enumerate() {
                if target == Some((which, index)) {
                    entries.push(Entry::Slot);
                }
                entries.push(Entry::Card(summary, which));
            }
            if target.is_some_and(|(s, at)| s == which && at >= count) {
                entries.push(Entry::Slot);
            }
        };
        let pinned = without(&groups.pinned);
        if !pinned.is_empty() || dragging {
            section(&mut entries, Section::Pinned, pinned);
        }
        section(&mut entries, Section::Active, without(&groups.active));
        let settled = without(&groups.settled);
        let searching = !self.chats.query.trim().is_empty();
        if !groups.settled.is_empty() || dragging {
            let open = (self.chats.settled_open || searching) && !settled.is_empty();
            entries.push(Entry::Shelf(groups.settled.len(), open));
            if open {
                entries.extend(settled.into_iter().map(Entry::Slim));
            }
        }
        entries
    }

    /// Where the dragged chat would land: the section its middle is over,
    /// and the place among that section's chats (their middles above it).
    fn drag_target(&self, groups: &lifecycle::Groups, centre: f32, viewport: f32) -> Option<(Section, usize)> {
        let (placed, _) = lay_out(self.entries(groups, false), 0., viewport);
        let top_of = |key: &str| placed.iter().find(|(e, _)| e.key() == key).map(|(_, y)| *y);
        let active_label = top_of("label:Active").unwrap_or(0.);
        let shelf = top_of("shelf").unwrap_or(f32::MAX);
        let section = if centre >= shelf {
            Section::Settled
        } else if centre < active_label + LABEL / 2. {
            Section::Pinned
        } else {
            Section::Active
        };
        if section == Section::Settled {
            return Some((Section::Settled, 0));
        }
        let above = placed.iter().filter(|(e, y)| matches!(e, Entry::Card(_, s) if *s == section) && y + (CARD + 2. * BAND) / 2. < centre).count();
        Some((section, above))
    }

    /// The pointer moved during a drag: lift past 6 px, follow it.
    fn drag_moved(&mut self, event: &DragMoveEvent<ChatDrag>, cx: &mut Context<Self>) {
        let id = event.drag(cx).id.clone();
        let position = event.event.position;
        if self.chats.drag.as_ref().is_none_or(|d| d.id != id) {
            // The press it started from (gpui starts a drag after 2 px).
            let origin = self.chats.press.as_ref().filter(|(p, _)| *p == id).map(|(_, at)| *at).unwrap_or(position);
            let row_top = self.chats.shown.get(&format!("row:{id}")).copied().unwrap_or(0.) + BAND;
            let content = f32::from(origin.y - self.chats.viewport.get().top() - self.chats.scroll.offset().y);
            self.chats.drag = Some(ListDrag { id, origin, grab: content - row_top + BAND, pointer: f32::from(origin.y), moved: false, target: None, dropped: None });
        }
        let Some(drag) = self.chats.drag.as_mut().filter(|d| d.dropped.is_none()) else { return };
        drag.pointer = f32::from(position.y);
        if !drag.moved && ((position - drag.origin).magnitude() as f32) < DRAG_DISTANCE {
            return;
        }
        drag.moved = true;
        cx.notify();
    }

    /// Released: a press that never lifted is a click; a drag glides into its slot.
    fn drag_dropped(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.chats.drag.as_mut() {
            Some(drag) if drag.moved && drag.target.is_some() => drag.dropped = Some(Instant::now()),
            Some(drag) if drag.moved => self.chats.drag = None,
            _ => {
                self.chats.drag = None;
                self.choose_chat(id.to_owned(), window, cx);
            }
        }
        cx.notify();
    }

    /// The list: search and New chat, then the chats, the shelf at the foot.
    pub(super) fn render_chat_list(&mut self, pal: ::ui::Colors, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now_wall = now_ms();
        let now = Instant::now();
        let summaries = self.listed_chats(cx);
        let groups = lifecycle::group_threads_ordered(&summaries, now_wall, &self.chats.query, &self.chats.order);
        self.tick_chat_list(summaries.iter().any(|s| s.status.busy()), cx);
        // Messages across chats (`chat_search`), below the chats the query names.
        let query = self.chats.query.clone();
        self.sync_message_search(&query, cx);
        let listed_ids: std::collections::HashSet<String> = groups.pinned.iter().chain(&groups.active).chain(&groups.settled).map(|s| s.id.clone()).collect();
        let messages = self.message_hits_shown(&listed_ids);
        let viewport = self.chats.viewport.get();
        let viewport_height = f32::from(viewport.size.height);
        let scroll_y = f32::from(self.chats.scroll.offset().y);

        // A drag that ended outside the list leaves the chat where it was.
        if self.chats.drag.as_ref().is_some_and(|d| d.dropped.is_none()) && !cx.has_active_drag() {
            self.chats.drag = None;
        }
        let dragged = self.chats.drag.as_ref().filter(|d| d.moved).and_then(|d| summaries.iter().find(|s| s.id == d.id).cloned());
        let from = dragged.as_ref().map(|s| lifecycle::section_of(s, now_wall));
        let mut moving = false;
        if let (Some(drag), true) = (self.chats.drag.clone(), dragged.is_some()) {
            if drag.dropped.is_none() {
                // Near the list's top or foot, it scrolls (dnd-kit's autoscroll).
                let (top, bottom) = (f32::from(viewport.top()), f32::from(viewport.bottom()));
                let step = if drag.pointer < top + 32. { 8. } else if drag.pointer > bottom - 32. { -8. } else { 0. };
                if step != 0. {
                    let offset = self.chats.scroll.offset();
                    self.chats.scroll.set_offset(point(offset.x, (offset.y + px(step)).min(px(0.))));
                    moving = true;
                }
                let centre = drag.pointer - top - scroll_y - drag.grab + (CARD + 2. * BAND) / 2.;
                let target = self.drag_target(&groups, centre, viewport_height);
                if let Some(d) = self.chats.drag.as_mut() {
                    d.target = target;
                }
            }
        }
        let target = self.chats.drag.as_ref().and_then(|d| d.target);
        let slot_height = if dragged.is_some() { CARD + 2. * BAND } else { 0. };
        let (placed, content_height) = lay_out(self.entries(&groups, true), slot_height, if messages { 0. } else { viewport_height });
        let full_height = if messages { content_height } else { content_height.max(viewport_height) };

        let dragging = dragged.is_some();
        let mut inner = div().relative().mx(px(INSET)).h(px(full_height));
        for (entry, y) in placed {
            let (y, sliding) = self.chats.place(&entry.key(), y, now);
            moving |= sliding;
            let element = match &entry {
                Entry::Card(summary, section) => self.render_chat_card(summary, *section, None, pal, now_wall, cx),
                Entry::Slim(summary) => self.render_settled_row(summary, pal, cx),
                Entry::Label(section) => self.drag_label(*section, target.is_some_and(|(s, _)| s == *section), pal),
                Entry::Hint(section) => self.drop_hint(*section, pal),
                Entry::Shelf(count, open) => self.shelf_header(*count, *open, dragging, target.is_some_and(|(s, _)| s == Section::Settled), pal, cx),
                Entry::Slot => div().into_any_element(),
            };
            inner = inner.child(div().absolute().left_0().right_0().top(px(y)).child(element));
        }
        if groups.pinned.is_empty() && groups.active.is_empty() && groups.settled.is_empty() && !messages {
            let empty = if self.chats.query.trim().is_empty() { "No chats yet." } else { "No chats match." };
            inner = inner.child(div().px(px(10.)).py(px(12.)).text_style(::ui::Type::Small).text_color(pal.muted_foreground).child(empty));
        }

        // The dragged chat: under the pointer, or gliding into its slot once dropped.
        if let (Some(summary), Some(drag)) = (dragged.clone(), self.chats.drag.clone()) {
            let key = format!("row:{}", summary.id);
            let section = target.map(|(s, _)| s).or(from).unwrap_or(Section::Active);
            let verb = from.and_then(|from| lifecycle::drop_verb(from, section));
            let y = match drag.dropped {
                None => {
                    let y = (drag.pointer - f32::from(viewport.top()) - scroll_y - drag.grab).clamp(0., (full_height - CARD - 2. * BAND).max(0.));
                    self.chats.shown.insert(key.clone(), y);
                    self.chats.slides.remove(&key);
                    y
                }
                Some(at) => {
                    let to = self.chats.shown.get("slot").copied().unwrap_or(0.);
                    let (y, sliding) = self.chats.place(&key, to, now);
                    if !sliding || now.duration_since(at) >= SLIDE {
                        // Landed: the drop takes effect where the chat now sits.
                        if let Some((section, index)) = drag.target {
                            let id = summary.id.clone();
                            cx.defer_in(window, move |this, _, cx| {
                                if this.chats.drag.as_ref().is_some_and(|d| d.id == id && d.dropped.is_some()) {
                                    this.chats.drag = None;
                                    this.drop_chat(&id, section, index, cx);
                                }
                            });
                        }
                    }
                    y
                }
            };
            let card = self.render_chat_card(&summary, section, Some(verb), pal, now_wall, cx);
            inner = inner.child(div().absolute().left_0().right_0().top(px(y)).child(card));
            moving = true;
        }
        if moving {
            window.request_animation_frame();
        }

        let list = div()
            .id("chat-list-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.chats.scroll)
            .child(::ui::measure(self.chats.viewport.clone()))
            .child(inner)
            .children(self.render_message_hits(&listed_ids, pal, cx))
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<ChatDrag>, _, cx| this.drag_moved(event, cx)))
            .on_drop(cx.listener(|this, drop: &ChatDrag, window, cx| this.drag_dropped(&drop.id.clone(), window, cx)));
        let search_hover = pal.foreground.opacity(0.08);
        div()
            .id("chat-list")
            .w(px(LIST_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(pal.border)
            .bg(pal.surface)
            .font_family(::ui::FONT)
            .child(
                // T3's header: a borderless search row and New chat.
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .p(px(INSET))
                    .flex_none()
                    .child(
                        div()
                            .id("chat-list-search")
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(px(32.))
                            .flex_1()
                            .min_w_0()
                            .px(px(8.))
                            .rounded(px(8.))
                            .hover(move |s| s.bg(search_hover))
                            .child(::ui::Icon::new("search").size_px(px(16.)).color(pal.muted_foreground.opacity(0.7)))
                            .child(::ui::TextField::input(&self.chats.search).bare().input_text_size(px(14.)).flex_1().min_w_0())
                            .relative()
                            .child(super::probe::probe("chat-list-search")),
                    )
                    // Scheduled chats (`schedules_dialog`).
                    .child(div().relative().child(::ui::Button::new("chat-list-schedules").icon("calendar-clock").ghost().small().w(px(28.)).h(px(28.)).tooltip("Scheduled chats").on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_schedules(window, cx)))).child(super::probe::probe("chat-list-schedules")))
                    .child(::ui::Button::new("chat-list-new").icon("square-pen").ghost().small().w(px(28.)).h(px(28.)).tooltip("New chat").on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.chats.drawer_open = false;
                        this.new_chat(window, cx);
                    }))),
            )
            .child(list)
            .into_any_element()
    }

    /// A section's label while a chat is dragged: its name and a rule,
    /// in the accent colour when the chat would land in it.
    fn drag_label(&self, section: Section, target: bool, pal: ::ui::Colors) -> AnyElement {
        let (text, line) = if target { (pal.primary, pal.primary.opacity(0.5)) } else { (pal.foreground.opacity(0.8), pal.foreground.opacity(0.25)) };
        div()
            .h(px(LABEL))
            .px(px(8.))
            .pt(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(16.))
                    .text_style(::ui::Type::Small)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text)
                    .child(if section == Section::Pinned { "Pinned" } else { "Chats" })
                    .child(div().flex_1().h(px(1.)).bg(line)),
            )
            .into_any_element()
    }

    /// An empty section's drop place while a chat is dragged.
    fn drop_hint(&self, section: Section, pal: ::ui::Colors) -> AnyElement {
        div()
            .py(px(BAND))
            .mx(px(2.))
            .child(
                div()
                    .h(px(HINT))
                    .rounded(px(8.))
                    .border_1()
                    .border_dashed()
                    .border_color(pal.foreground.opacity(0.25))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_style(::ui::Type::Small)
                    .text_color(pal.foreground.opacity(0.8))
                    .child(if section == Section::Pinned { "Drop here to pin" } else { "Drop here" }),
            )
            .into_any_element()
    }

    /// The Settled shelf's header (T3's `CollapsibleSectionHeader`): its
    /// name with the count while folded, a rule and a chevron.
    fn shelf_header(&self, count: usize, open: bool, dragging: bool, target: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let (text, line) = if target {
            (pal.primary, pal.primary.opacity(0.5))
        } else if dragging {
            (pal.foreground.opacity(0.8), pal.foreground.opacity(0.25))
        } else {
            (pal.muted_foreground.opacity(0.6), pal.border.opacity(0.6))
        };
        let hover = pal.foreground.opacity(0.8);
        div()
            .id("chat-list-settled")
            .mx(px(2.))
            .h(px(SHELF))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .cursor_pointer()
            .text_style(::ui::Type::Small)
            .font_weight(FontWeight::MEDIUM)
            .text_color(text)
            .when(!dragging, |d| d.hover(move |s| s.text_color(hover)))
            .child(if open { "Settled".to_owned() } else { format!("Settled ({count})") })
            .child(div().flex_1().min_w(px(8.)).h(px(1.)).bg(line))
            .child(::ui::Icon::new(if open { "chevron-down" } else { "chevron-up" }).size_px(px(12.)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.chats.settled_open = !open;
                cx.notify();
            }))
            .into_any_element()
    }

    /// The meta line's end: the status with its icon, or the time.
    fn status_slot(&self, summary: &ThreadSummary, shown: bool, pal: ::ui::Colors, now: Millis) -> AnyElement {
        match status(summary, self.chats.visited.get(&summary.id).copied(), shown, now) {
            Some((label, tone)) => {
                let (icon, color) = match tone {
                    ::ui::Tone::Warning => ("shield-question-mark", pal.warning),
                    ::ui::Tone::Accent => ("circle-dashed", pal.info),
                    ::ui::Tone::Neutral => ("circle-dot-dashed", pal.muted_foreground),
                    ::ui::Tone::Danger => ("circle-alert", pal.danger),
                    _ => ("circle-check", pal.success),
                };
                // T3's 16 px status icons; a working chat's breathes (`ui::Pulse`).
                let mark = ::ui::Icon::new(icon).size(::ui::IconSize::Md).color(color);
                let mark = if tone == ::ui::Tone::Accent { ::ui::Pulse::new(SharedString::from(format!("chat-list-pulse-{}", summary.id)), mark).into_any_element() } else { mark.into_any_element() };
                div().flex().items_center().gap(px(4.)).text_style(::ui::Type::Small).font_weight(FontWeight::MEDIUM).tabular_nums().text_color(color).child(mark).child(label).into_any_element()
            }
            None => div().text_style(::ui::Type::Small).tabular_nums().text_color(pal.muted_foreground).child(lifecycle::short_time(summary.last_activity_at, now)).into_any_element(),
        }
    }

    /// The badge a lifted chat wears: what dropping it here does.
    fn verb_badge(verb: DropVerb, pal: ::ui::Colors) -> AnyElement {
        let icon = match verb {
            DropVerb::Pin => "pin",
            DropVerb::Unpin => "pin-off",
            DropVerb::Settle => "circle-check",
            DropVerb::Unsettle => "undo-2",
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(20.))
            .px(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(pal.primary.opacity(0.4))
            .bg(pal.primary.opacity(0.1))
            .text_style(::ui::Type::Caption)
            .font_weight(FontWeight::MEDIUM)
            .text_color(pal.primary)
            .child(::ui::Icon::new(icon).size_px(px(12.)).color(pal.primary))
            .child(verb.label())
            .into_any_element()
    }

    /// A pinned or active chat (T3's card, 78 px): the agent's mark and
    /// name, a pin and the status or time; the title; the latest message.
    /// `lifted` draws the dragged chat, with what dropping it here does.
    fn render_chat_card(&self, summary: &ThreadSummary, section: Section, lifted: Option<Option<DropVerb>>, pal: ::ui::Colors, now: Millis, cx: &mut Context<Self>) -> AnyElement {
        let id = summary.id.clone();
        let shown = self.thread.as_deref() == Some(id.as_str());
        let is_lifted = lifted.is_some();
        let hovered = !is_lifted && self.chats.drag.is_none() && self.chats.hovered.as_deref() == Some(id.as_str());
        let renaming = self.chats.renaming.as_ref().filter(|(r, _)| *r == id).map(|(_, input)| input.clone());
        let title: AnyElement = match renaming {
            Some(input) => ::ui::TextField::input(&input).xsmall().w_full().into_any_element(),
            None => div().w_full().whitespace_nowrap().overflow_hidden().text_ellipsis().text_style(::ui::Type::Large).font_weight(FontWeight::MEDIUM).text_color(pal.foreground).child(summary.title.clone()).into_any_element(),
        };
        // Hovering swaps the status for Settle in the line's flow: the name gives way.
        let end: AnyElement = match lifted {
            Some(Some(verb)) => Self::verb_badge(verb, pal),
            _ if hovered => {
                let settle_id = id.clone();
                ::ui::Button::new(SharedString::from(format!("chat-list-settle-{id}")))
                    .icon("check")
                    .label("Settle")
                    .ghost()
                    .xsmall()
                    .tooltip("Settle: move it to the shelf below")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.organize_chat(&settle_id, OrganizeAction::Settle, cx);
                    }))
                    .into_any_element()
            }
            _ => self.status_slot(summary, shown, pal, now),
        };
        let agent = summary.provider;
        let surface = if is_lifted {
            super::mix(pal.foreground, pal.surface, 0.11)
        } else if shown {
            pal.foreground.opacity(0.11)
        } else if hovered {
            pal.foreground.opacity(0.08)
        } else {
            gpui_kit::transparent_black()
        };
        let preview = if summary.preview.is_empty() { "No messages yet".to_owned() } else { summary.preview.clone() };
        let card = div()
            .id(SharedString::from(if is_lifted { format!("chat-list-lifted-{id}") } else { format!("chat-list-{id}") }))
            .relative()
            .h(px(CARD))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(surface)
            .when(is_lifted, |d| d.shadow_lg().cursor_grabbing())
            .when(!is_lifted, |d| d.cursor_pointer())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(20.))
                    .min_w_0()
                    .child(super::model_picker::provider_icon(agent, 14., pal.muted_foreground))
                    .when(summary.lifecycle.pinned_at.is_some() && section == Section::Pinned, |d| d.child(::ui::Icon::new("pin").size_px(px(12.)).color(pal.muted_foreground)))
                    .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_style(::ui::Type::Small).font_weight(FontWeight::MEDIUM).text_color(pal.muted_foreground).child(agent.name()))
                    .children(origin_marks(summary, pal))
                    .child(div().flex_none().flex().items_center().h(px(20.)).child(end)),
            )
            .child(div().mt(px(4.)).h(px(20.)).flex().items_center().min_w_0().child(title))
            .child(div().mt(px(2.)).h(px(16.)).whitespace_nowrap().overflow_hidden().text_ellipsis().text_style(::ui::Type::Small).text_color(pal.muted_foreground).child(preview));
        let band = div().py(px(BAND));
        if is_lifted {
            return band.child(card).into_any_element();
        }
        let (open_id, rename_id, rename_title, press_id, hover_id) = (id.clone(), id.clone(), summary.title.clone(), id.clone(), id.clone());
        let _ = open_id;
        band.child(
            card.child(self.row_measure(&id))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| this.hover_row(&hover_id, *hovered, cx)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, _| this.chats.press = Some((press_id.clone(), event.position))))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.click_count() >= 2 {
                        this.start_rename(rename_id.clone(), rename_title.clone(), window, cx);
                    } else {
                        this.choose_chat(rename_id.clone(), window, cx);
                    }
                }))
                .on_drag(ChatDrag { id: id.clone() }, |_, _, _, cx| cx.new(|_| NoGhost))
                .context_menu(self.chat_menu(summary, false, cx)),
        )
        .into_any_element()
    }

    fn hover_row(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        let next = if hovered {
            Some(id.to_owned())
        } else if self.chats.hovered.as_deref() == Some(id) {
            None
        } else {
            self.chats.hovered.clone()
        };
        if next != self.chats.hovered {
            self.chats.hovered = next;
            cx.notify();
        }
    }

    /// A settled chat (36 px): the agent's mark, the title and when it
    /// wrapped up; hovering offers Un-settle.
    fn render_settled_row(&self, summary: &ThreadSummary, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let id = summary.id.clone();
        let shown = self.thread.as_deref() == Some(id.as_str());
        let hovered = self.chats.drag.is_none() && self.chats.hovered.as_deref() == Some(id.as_str());
        let end: AnyElement = if hovered {
            let unsettle_id = id.clone();
            ::ui::Button::new(SharedString::from(format!("chat-list-unsettle-{id}")))
                .icon("undo-2")
                .ghost()
                .xsmall()
                .tooltip("Un-settle")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.organize_chat(&unsettle_id, OrganizeAction::Unsettle, cx);
                }))
                .into_any_element()
        } else {
            div().text_style(::ui::Type::Small).tabular_nums().text_color(pal.muted_foreground).child(lifecycle::short_time(lifecycle::settled_time(summary), now_ms())).into_any_element()
        };
        let (open_id, press_id, hover_id) = (id.clone(), id.clone(), id.clone());
        div()
            .id(SharedString::from(format!("chat-list-{id}")))
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(SLIM))
            .px(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(shown, |d| d.bg(pal.foreground.opacity(0.11)))
            .when(!shown && hovered, |d| d.bg(pal.foreground.opacity(0.08)))
            .child(div().flex_none().opacity(if hovered || shown { 1. } else { 0.4 }).child(super::model_picker::provider_icon(summary.provider, 14., pal.muted_foreground)))
            .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_style(::ui::Type::Large).text_color(if hovered || shown { pal.foreground } else { pal.muted_foreground }).child(summary.title.clone()))
            .child(div().flex_none().flex().items_center().child(end))
            .child(self.row_measure(&id))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| this.hover_row(&hover_id, *hovered, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, _| this.chats.press = Some((press_id.clone(), event.position))))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.choose_chat(open_id.clone(), window, cx)))
            .on_drag(ChatDrag { id: id.clone() }, |_, _, _, cx| cx.new(|_| NoGhost))
            .context_menu(self.chat_menu(summary, true, cx))
            .into_any_element()
    }

    /// Records where row `id` is drawn.
    fn row_measure(&self, id: &str) -> impl IntoElement {
        let (rows, id) = (self.chats.rows.clone(), id.to_owned());
        canvas(
            move |bounds, _, _| {
                rows.borrow_mut().insert(id.clone(), bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Regenerate title (T3 Code's thread menu): the agent names the chat
    /// again from its conversation; the conversation note keeps its file name.
    pub fn regenerate_title(&mut self, id: &str, cx: &mut Context<Self>) {
        self.list_command(id, Command::RegenerateTitle { thread: id.to_owned() }, cx);
    }

    /// Pin or Unpin, Settle or Un-settle, Rename…, Regenerate title, Delete chat.
    fn chat_menu(&self, summary: &ThreadSummary, settled: bool, cx: &mut Context<Self>) -> impl Fn(::ui::menu::PopupMenu, &mut Window, &mut Context<::ui::menu::PopupMenu>) -> ::ui::menu::PopupMenu + 'static {
        let pane = cx.entity().downgrade();
        let (id, title, pinned) = (summary.id.clone(), summary.title.clone(), summary.lifecycle.pinned_at.is_some());
        move |menu, _, cx| {
            let act = |action: OrganizeAction| {
                let (pane, id) = (pane.clone(), id.clone());
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = pane.update(cx, |this, cx| this.organize_chat(&id, action, cx));
                }
            };
            let (rename, delete) = ((pane.clone(), id.clone(), title.clone()), (pane.clone(), id.clone(), title.clone()));
            let retitle = (pane.clone(), id.clone());
            // "Regenerating title…" while a title run is under way.
            let titling = pane.upgrade().is_some_and(|this| this.read(cx).hub.read(cx).service.engine().thread(&id).is_some_and(|t| t.titling.is_some()));
            menu.item(PopupMenuItem::new(if pinned { "Unpin" } else { "Pin" }).icon(::ui::menu::icon(if pinned { "pin-off" } else { "pin" })).on_click(act(if pinned { OrganizeAction::Unpin } else { OrganizeAction::Pin })))
                .item(PopupMenuItem::new(if settled { "Un-settle" } else { "Settle" }).icon(::ui::menu::icon(if settled { "undo-2" } else { "check" })).on_click(act(if settled { OrganizeAction::Unsettle } else { OrganizeAction::Settle })))
                .item(PopupMenuItem::new("Rename…").icon(::ui::menu::icon("pencil")).on_click(move |_, window, cx| {
                    let (pane, id, title) = rename.clone();
                    let _ = pane.update(cx, |this, cx| this.start_rename(id, title, window, cx));
                }))
                .item(PopupMenuItem::new(if titling { "Regenerating title…" } else { "Regenerate title" }).icon(::ui::menu::icon("sparkles")).disabled(titling).on_click(move |_, _, cx| {
                    let (pane, id) = retitle.clone();
                    let _ = pane.update(cx, |this, cx| this.regenerate_title(&id, cx));
                }))
                .item(PopupMenuItem::new("Copy link").icon(::ui::menu::icon("link")).on_click({
                    let (id, title) = (id.clone(), title.clone());
                    move |_, _, cx| {
                        crate::chat::links::copy_chat_link(&id, &title, cx);
                    }
                }))
                .separator()
                .item(PopupMenuItem::new("Delete chat").icon(::ui::menu::icon("trash")).on_click(move |_, window, cx| {
                    let (pane, id, title) = delete.clone();
                    let _ = pane.update(cx, |this, cx| this.delete_chat(id, title, window, cx));
                }))
        }
    }
}
