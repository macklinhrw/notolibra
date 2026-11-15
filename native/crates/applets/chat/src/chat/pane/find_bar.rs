//! Find in chat (⌘F; T3 Code's `ThreadFindBar` and `useThreadFind`,
//! behaviour only): a bar at the top of the timeline, the count, and the
//! matches marked in the text (`super::super::find` finds them).
//!
//! - ⌘F opens the bar and focuses it (again: selects its text); Esc closes
//!   it, clears the marks and focuses the composer.
//! - Typing searches off the UI thread (the chat's index is built once and
//!   kept, rebuilt only for what changed) and goes to the first match at or
//!   after the top of the view. Enter or ⌘G goes to the next, ⇧Enter or
//!   ⇧⌘G the previous, wrapping. Going to a match opens its fold, its
//!   group's earlier steps and its step, and scrolls it into view.
//! - While a reply is written the count follows (300 ms after a change)
//!   and the current match stays the same match; the view doesn't move.

use super::*;
use crate::chat::find::{self as core, Field, FindIndex, IndexCache, Match};
use ::ui::{InputEscape, InputEvent, InputState};
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Instant;

actions!(chat_find, [FindInChat, FindNextInChat, FindPreviousInChat]);

const BAR: &str = "ChatFindBar";

/// How long typing waits before searching, and a reply's change before the
/// count follows it (T3's 300 ms).
const TYPING_MS: u64 = 40;
const REFRESH_MS: u64 = 300;

/// What the bar asks of the pane.
pub enum BarEvent {
    Query(String),
    Step(bool),
    Close,
}

impl EventEmitter<BarEvent> for ChatFindBar {}

pub struct ChatFindBar {
    input: Entity<InputState>,
    count: String,
    none: bool,
    can_step: bool,
    /// Where the bar was drawn (for the checks).
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    _subscriptions: Vec<Subscription>,
}

impl ChatFindBar {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in chat"));
        let subscriptions = vec![cx.subscribe_in(&input, window, |_, input, event: &InputEvent, _, cx| match event {
            InputEvent::Change => {
                let query = input.read(cx).value().to_string();
                cx.emit(BarEvent::Query(query));
            }
            InputEvent::PressEnter { shift, .. } => cx.emit(BarEvent::Step(!*shift)),
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
        })];
        ChatFindBar { input, count: String::new(), none: false, can_step: false, bounds: Default::default(), _subscriptions: subscriptions }
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window)
    }
}

impl Render for ChatFindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *::ui::colors(cx);
        let entity = cx.entity();
        let emit = |event: fn() -> BarEvent| {
            let entity = entity.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| entity.update(cx, |_, cx| cx.emit(event()))
        };
        let button = |id: &'static str| ::ui::Button::new(id).quiet().xsmall().tab_stop(false);
        ::ui::floating_surface(&c)
            .id("chat-find-bar")
            .key_context(BAR)
            .occlude()
            .on_action(cx.listener(|_, _: &InputEscape, _, cx| cx.emit(BarEvent::Close)))
            .on_action(cx.listener(|_, _: &FindPreviousInChat, _, cx| cx.emit(BarEvent::Step(false))))
            .on_action(cx.listener(|_, _: &FindNextInChat, _, cx| cx.emit(BarEvent::Step(true))))
            .relative()
            .w_full()
            .flex()
            .items_center()
            .gap(px(3.))
            .p(px(5.))
            .child(::ui::measure(self.bounds.clone()))
            .child(::ui::TextField::new(&self.input).xsmall().flex_1().min_w_0())
            .child(
                div()
                    .flex_none()
                    .min_w(px(44.))
                    .px(px(4.))
                    .text_style(::ui::Type::Caption)
                    .tabular_nums()
                    .text_color(if self.none { c.danger } else { c.muted_foreground })
                    .text_center()
                    .whitespace_nowrap()
                    .child(self.count.clone()),
            )
            .child(
                button("chat-find-previous")
                    .icon("arrow-up")
                    .disabled(!self.can_step)
                    .tooltip_with(::ui::Tip::new("Previous match").shortcut("⇧↵"))
                    .on_click(emit(|| BarEvent::Step(false))),
            )
            .child(
                button("chat-find-next")
                    .icon("arrow-down")
                    .disabled(!self.can_step)
                    .tooltip_with(::ui::Tip::new("Next match").shortcut("↵"))
                    .on_click(emit(|| BarEvent::Step(true))),
            )
            .child(
                button("chat-find-close")
                    .icon("x")
                    .tooltip_with(::ui::Tip::new("Close").shortcut("Esc"))
                    .on_click(emit(|| BarEvent::Close)),
            )
    }
}

/// Why a search ran: the query changed (go to the first match from the
/// view), or the chat did (keep the current match, don't move).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    Typed,
    Refresh,
}

/// Find's state in a pane.
#[derive(Default)]
pub(super) struct FindState {
    bar: Option<Entity<ChatFindBar>>,
    query: String,
    index: Option<Arc<FindIndex>>,
    /// The chat changed since the index was built.
    changes: u64,
    indexed_at: u64,
    cache: Arc<Mutex<IndexCache>>,
    matches: Arc<Vec<Match>>,
    total: usize,
    current: Option<usize>,
    searching: bool,
    generation: u64,
    task: Option<Task<()>>,
    refresh: Option<Task<()>>,
    /// Frames left to bring the current match into view.
    reveal: Rc<Cell<u8>>,
    /// Where the current match was painted (window coordinates).
    current_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The scrolling box (a step's command or output) holding the current match.
    pre_scroll: ScrollHandle,
    pre_holds_current: Rc<Cell<bool>>,
    /// Background times: (index ms, search ms) of each search, for the checks.
    pub timings: Vec<(f64, f64)>,
    /// A message the next typed search goes to first (a search result or back-link).
    target: Option<String>,
    _subscription: Option<Subscription>,
}

/// The current match, as something that survives a new search: its item,
/// field and which of that field's matches it is.
fn identity(index: &FindIndex, matches: &[Match], current: usize) -> Option<(String, Field, usize)> {
    let m = matches.get(current)?;
    let nth = matches[..current].iter().rev().take_while(|o| o.item == m.item).filter(|o| o.field == m.field).count();
    Some((index.items.get(m.item as usize)?.key.clone(), m.field, nth))
}

fn items_range(matches: &[Match], item: u32) -> Range<usize> {
    matches.partition_point(|m| m.item < item)..matches.partition_point(|m| m.item <= item)
}

impl ChatPane {
    pub(super) fn find_open(&self) -> bool {
        self.find.bar.is_some()
    }

    pub(super) fn find_active(&self) -> bool {
        self.find.bar.is_some() && !self.find.query.trim().is_empty()
    }

    /// ⌘F: opens the bar, or focuses it and selects its text. With a query,
    /// searches again from the view (T3's `openThreadFind`).
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.bar.is_none() {
            let bar = cx.new(|cx| ChatFindBar::new(window, cx));
            self.find._subscription = Some(cx.subscribe_in(&bar, window, |this, _, event: &BarEvent, window, cx| match event {
                BarEvent::Query(query) => this.find_query(query.clone(), cx),
                BarEvent::Step(forward) => this.find_step(if *forward { 1 } else { -1 }, cx),
                BarEvent::Close => this.close_find(window, cx),
            }));
            self.find.bar = Some(bar);
            // Opening find is navigating: following the tail stops.
            self.list.set_follow_mode(FollowMode::Normal);
        } else if self.find_active() {
            self.find_search(Why::Typed, cx);
        }
        if let Some(bar) = &self.find.bar {
            bar.update(cx, |bar, cx| bar.focus(window, cx));
        }
        cx.notify();
    }

    /// Opens find with `query`, going first to its match in `message` (a
    /// search result opened, a citation's back-link followed).
    pub(super) fn find_in_message(&mut self, query: &str, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(window, cx);
        self.find.target = Some(message.to_owned());
        if let Some(bar) = &self.find.bar {
            let text = query.to_owned();
            bar.update(cx, |bar, cx| bar.input.update(cx, |input, cx| input.set_value(text, window, cx)));
        }
        self.find.query = query.to_owned();
        self.find_search(Why::Typed, cx);
    }

    /// Esc: closes the bar, clears the marks and focuses the composer.
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_find();
        self.list.remeasure_items(0..self.rows.len());
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    /// Closes find without moving focus (another chat is shown). The index
    /// cache is kept for the same chat only.
    pub(super) fn reset_find(&mut self) {
        let cache = std::mem::take(&mut self.find.cache);
        let index = self.find.index.take();
        let timings = std::mem::take(&mut self.find.timings);
        let changes = self.find.changes;
        let indexed_at = self.find.indexed_at;
        self.find = FindState { cache, index, timings, changes, indexed_at, ..Default::default() };
    }

    /// The chat being searched was switched: nothing of the old one is kept.
    pub(super) fn forget_find(&mut self) {
        self.find = FindState { timings: std::mem::take(&mut self.find.timings), ..Default::default() };
    }

    /// The chat changed (a message, a step, a reply growing): the count
    /// follows soon, keeping the current match.
    pub(super) fn find_content_changed(&mut self, cx: &mut Context<Self>) {
        self.find.changes += 1;
        if !self.find_active() || self.find.refresh.is_some() {
            return;
        }
        self.find.refresh = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(REFRESH_MS)).await;
            let _ = this.update(cx, |this, cx| {
                this.find.refresh = None;
                if this.find_active() {
                    this.find_search(Why::Refresh, cx);
                }
            });
        }));
    }

    fn find_query(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.find.query {
            return;
        }
        self.find.query = query;
        self.find_search(Why::Typed, cx);
    }

    /// Searches off the UI thread (building the index first if the chat
    /// changed); a newer search replaces it.
    fn find_search(&mut self, why: Why, cx: &mut Context<Self>) {
        self.find.generation += 1;
        let generation = self.find.generation;
        let query = self.find.query.clone();
        if query.trim().is_empty() {
            self.find.task = None;
            self.find.searching = false;
            self.find.matches = Default::default();
            self.find.total = 0;
            self.find.current = None;
            self.update_find_bar(cx);
            self.list.remeasure_items(0..self.rows.len());
            cx.notify();
            return;
        }
        let rebuild = self.find.index.is_none() || self.find.indexed_at != self.find.changes;
        let snapshot = if rebuild {
            let Some(mut record) = self.record(cx).cloned() else { return };
            // Reports hidden in Learn aren't searched either.
            if self.hide_reports {
                record.messages.retain(|m| super::agent_report(&m.id, &m.text).is_none());
            }
            let writing: Vec<ChatMessage> =
                record.messages.iter().filter(|m| m.role == Role::Assistant && m.is_streaming()).map(|m| (**m).clone()).collect();
            let shown: HashMap<String, String> = writing.iter().map(|m| (m.id.clone(), self.shown(m, cx).text)).collect();
            Some((record, shown))
        } else {
            None
        };
        let changes = self.find.changes;
        let index = self.find.index.clone();
        let cache = self.find.cache.clone();
        self.find.searching = true;
        self.update_find_bar(cx);
        let wait = if why == Why::Typed { TYPING_MS } else { 0 };
        self.find.task = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            let work = cx.background_spawn(async move {
                let started = Instant::now();
                let index = match (snapshot, index) {
                    (Some((record, shown)), _) => {
                        Arc::new(core::build_index(&record, &shown, &mut cache.lock().unwrap_or_else(|e| e.into_inner())))
                    }
                    (None, Some(index)) => index,
                    (None, None) => return None,
                };
                let indexed = started.elapsed().as_secs_f64() * 1000.;
                let found = core::search(&index, &query);
                Some((index, found, indexed, started.elapsed().as_secs_f64() * 1000. - indexed))
            });
            let Some((index, (matches, total), indexed, searched)) = work.await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.find.generation != generation {
                    return;
                }
                this.find.timings.push((if rebuild { indexed } else { 0. }, searched));
                if rebuild {
                    this.find.indexed_at = changes;
                }
                this.find_results(why, index, matches, total, cx);
            });
        }));
    }

    fn find_results(&mut self, why: Why, index: Arc<FindIndex>, matches: Vec<Match>, total: usize, cx: &mut Context<Self>) {
        let kept = match (why, &self.find.index, self.find.current) {
            (Why::Refresh, Some(old), Some(current)) => identity(old, &self.find.matches, current),
            _ => None,
        };
        let previous = self.find.current;
        self.find.index = Some(index.clone());
        self.find.matches = Arc::new(matches);
        self.find.total = total;
        self.find.searching = false;
        let matches = self.find.matches.clone();
        let target = self.find.target.take();
        self.find.current = match why {
            Why::Typed => target
                .and_then(|message| {
                    let item = *index.by_key.get(&core::message_key(&message))?;
                    let range = items_range(&matches, item as u32);
                    (range.start < range.end).then_some(range.start)
                })
                .or_else(|| self.first_from_view(&index, &matches)),
            Why::Refresh => match kept {
                Some((key, field, nth)) => match index.by_key.get(&key) {
                    Some(&item) => {
                        let range = items_range(&matches, item as u32);
                        let same = matches[range.clone()]
                            .iter()
                            .enumerate()
                            .filter(|(_, m)| m.field == field)
                            .nth(nth)
                            .map(|(i, _)| range.start + i);
                        same.or_else(|| (range.start < matches.len()).then_some(range.start))
                    }
                    None => previous.map(|p| p.min(matches.len().saturating_sub(1))).filter(|_| !matches.is_empty()),
                },
                None => previous.map(|p| p.min(matches.len().saturating_sub(1))).filter(|_| !matches.is_empty()),
            },
        };
        self.update_find_bar(cx);
        self.list.remeasure_items(0..self.rows.len());
        if why == Why::Typed && self.find.current.is_some() {
            self.reveal_find(cx);
        }
        cx.notify();
    }

    /// The first match at or after the top of the view (T3 starts from the
    /// viewport), wrapping to the first.
    fn first_from_view(&self, index: &FindIndex, matches: &[Match]) -> Option<usize> {
        if matches.is_empty() {
            return None;
        }
        let top = self.list.logical_scroll_top().item_ix;
        let item = self.rows.iter().skip(top).find_map(|row| match row {
            Row::User(id) | Row::Assistant(id, _) => index.by_key.get(&core::message_key(id)).copied(),
            Row::Work(ids, _) => ids.iter().find_map(|id| index.by_key.get(&core::step_key(id)).copied()),
            _ => None,
        });
        let at = item.map_or(0, |item| matches.partition_point(|m| (m.item as usize) < item));
        Some(if at < matches.len() { at } else { 0 })
    }

    /// Next (1) or previous (-1) match, wrapping, brought into view.
    pub fn find_step(&mut self, delta: i64, cx: &mut Context<Self>) {
        if !self.find_active() || self.find.matches.is_empty() {
            return;
        }
        let old = self.find.current;
        self.find.current = core::step(old, self.find.matches.len(), delta);
        for at in [old, self.find.current].into_iter().flatten() {
            self.repaint_find_item(at);
        }
        self.update_find_bar(cx);
        self.reveal_find(cx);
        cx.notify();
    }

    /// Draws again the rows of the item match `at` is in.
    fn repaint_find_item(&self, at: usize) {
        let (Some(index), Some(m)) = (&self.find.index, self.find.matches.get(at)) else { return };
        let Some(item) = index.items.get(m.item as usize) else { return };
        let rows = if let Some(id) = item.key.strip_prefix("m:") {
            self.message_rows(id)
        } else {
            let id = &item.key[2..];
            match self.rows.iter().position(|r| matches!(r, Row::Work(ids, _) if ids.iter().any(|s| s == id))) {
                Some(row) => row..row + 1,
                None => 0..0,
            }
        };
        if !rows.is_empty() {
            self.list.remeasure_items(rows);
        }
    }

    fn update_find_bar(&self, cx: &mut Context<Self>) {
        let Some(bar) = &self.find.bar else { return };
        let find = &self.find;
        let count = if find.searching && find.matches.is_empty() && find.total == 0 {
            "…".to_owned()
        } else {
            core::count_label(find.current, find.total, find.matches.len(), &find.query)
        };
        let none = !find.searching && find.total == 0 && !find.query.trim().is_empty();
        let can_step = !find.matches.is_empty();
        bar.update(cx, |bar, cx| {
            if bar.count != count || bar.none != none || bar.can_step != can_step {
                bar.count = count;
                bar.none = none;
                bar.can_step = can_step;
                cx.notify();
            }
        });
    }

    /// Opens what hides the current match (its fold, its group's earlier
    /// steps, its step) and scrolls it into view: its row first, then, once
    /// drawn, the match itself to a third of the way down.
    fn reveal_find(&mut self, cx: &mut Context<Self>) {
        let (Some(index), Some(at)) = (self.find.index.clone(), self.find.current) else { return };
        let Some(m) = self.find.matches.get(at).cloned() else { return };
        let Some(item) = index.items.get(m.item as usize) else { return };
        let key = item.key.clone();
        if self.find_row(&key, &m, cx).is_none()
            && let Some(fold) = index.folds.get(m.item as usize).cloned().flatten()
            && !self.work.unfolded.contains(&fold)
        {
            self.work.unfolded.insert(fold);
            self.rebuild(cx);
        }
        if let Some(step) = key.strip_prefix("s:")
            && let Some(row) = self.rows.iter().position(|r| matches!(r, Row::Work(ids, _) if ids.iter().any(|s| s == step)))
            && let Row::Work(ids, _) = &self.rows[row]
        {
            let place = ids.iter().position(|s| s == step).unwrap_or(0);
            let mut changed = false;
            // A finished group folded to its summary, or a live one's earlier steps.
            let folded = self.group_summarized(ids, cx) || (ids.len() > 4 && place < ids.len() - 4);
            if folded && self.work.groups.insert(ids[0].clone()) {
                changed = true;
            }
            if m.field != Field::Title && self.work.steps.insert(step.to_owned()) {
                changed = true;
            }
            if changed {
                self.list.remeasure_items(row..row + 1);
            }
        }
        let Some((row, line)) = self.find_row(&key, &m, cx) else { return };
        self.list.set_follow_mode(FollowMode::Normal);
        let view = f32::from(self.timeline_bounds.get().size.height).max(200.);
        // A message's line, estimated; the match's drawn place corrects it.
        let estimate = (line as f32 * f32::from(chat_metrics().line_height) - view / 3.).max(0.);
        self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(estimate) });
        self.find.current_at.set(None);
        self.find.pre_holds_current.set(false);
        self.find.pre_scroll = ScrollHandle::new();
        self.find.reveal.set(12);
        self.list.remeasure_items(row..row + 1);
    }

    /// The row a match is drawn in, and (for a message) its line in that row.
    fn find_row(&self, key: &str, m: &Match, cx: &App) -> Option<(usize, usize)> {
        if let Some(id) = key.strip_prefix("m:") {
            let rows = self.message_rows(id);
            if rows.is_empty() {
                return None;
            }
            let text = self.record(cx)?.messages.iter().find(|msg| msg.id == id).map(|msg| msg.text.clone())?;
            let start = (m.range.start as usize).min(text.len());
            let line = text.as_bytes()[..start].iter().filter(|b| **b == b'\n').count();
            let chunk = (line / super::super::markdown::CHUNK).min(rows.len() - 1);
            return Some((rows.start + chunk, line - chunk * super::super::markdown::CHUNK));
        }
        let id = key.strip_prefix("s:")?;
        self.rows.iter().position(|r| matches!(r, Row::Work(ids, _) if ids.iter().any(|s| s == id))).map(|row| (row, 0))
    }

    /// Find's marks for a message about to be drawn.
    pub(super) fn mark_doc(&self, id: &str, doc: &Rc<RefCell<MessageDoc>>, cx: &App) {
        let pal = ::ui::colors(cx);
        let mut doc = doc.borrow_mut();
        let ranges: Vec<(Range<u32>, bool)> = match (&self.find.index, self.find_active()) {
            (Some(index), true) => match index.by_key.get(&core::message_key(id)) {
                Some(&item) => {
                    let range = items_range(&self.find.matches, item as u32);
                    self.find.matches[range.clone()]
                        .iter()
                        .enumerate()
                        .map(|(i, m)| (m.range.clone(), Some(range.start + i) == self.find.current))
                        .collect()
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        if ranges.is_empty() && doc.find.ranges.is_empty() {
            return;
        }
        doc.find = super::super::markdown::FindMarks {
            ranges,
            fill: match_fill(pal),
            current_fill: current_fill(pal),
            current_at: self.find.current_at.clone(),
        };
    }

    /// A step's matches in `field` (byte ranges of its drawn text), the current one `true`.
    fn step_marks(&self, step: &str, field: Field) -> Vec<(Range<usize>, bool)> {
        let (Some(index), true) = (&self.find.index, self.find_active()) else { return Vec::new() };
        let Some(&item) = index.by_key.get(&core::step_key(step)) else { return Vec::new() };
        let range = items_range(&self.find.matches, item as u32);
        self.find.matches[range.clone()]
            .iter()
            .enumerate()
            .filter(|(_, m)| m.field == field)
            .map(|(i, m)| (m.range.start as usize..m.range.end as usize, Some(range.start + i) == self.find.current))
            .collect()
    }

    /// Whether the current match is in this step's `field`.
    pub(super) fn find_current_in(&self, step: &str, field: Field) -> bool {
        self.step_marks(step, field).iter().any(|(_, current)| *current)
    }

    pub(super) fn find_pre_scroll(&self) -> &ScrollHandle {
        &self.find.pre_scroll
    }

    /// A step's text with find's matches marked.
    pub(super) fn find_text(&self, step: &str, field: Field, text: String, pal: ::ui::Colors) -> AnyElement {
        let marks = self.step_marks(step, field);
        if marks.is_empty() {
            return text.into_any_element();
        }
        mark_text(
            text,
            marks,
            pal,
            Some((self.find.current_at.clone(), self.find.pre_holds_current.clone(), matches!(field, Field::Command | Field::Output))),
        )
    }

    /// Text drawn beside a step's title (its one-line command): every match marked.
    pub(super) fn find_inline(&self, text: String, pal: ::ui::Colors) -> AnyElement {
        if !self.find_active() || self.find.total == 0 {
            return text.into_any_element();
        }
        let marks: Vec<(Range<usize>, bool)> = core::ranges_in(&text, &self.find.query).into_iter().map(|r| (r, false)).collect();
        if marks.is_empty() {
            return text.into_any_element();
        }
        mark_text(text, marks, pal, None)
    }

    /// The bar, at the top right of the timeline (T3's place), as wide as
    /// a narrow pane allows.
    pub(super) fn render_find_bar(&self) -> Option<AnyElement> {
        let bar = self.find.bar.clone()?;
        let width = (self.content_width() - 24.).clamp(160., 380.);
        Some(div().absolute().top(px(46.)).right(px(12.)).w(px(width)).child(bar).into_any_element())
    }

    /// After the timeline is painted: moves the current match a third of the
    /// way down when it was drawn out of view (and scrolls a step's command
    /// or output box to it).
    pub(super) fn find_reveal_canvas(&self) -> impl IntoElement {
        let (reveal, at, list, pre, in_pre) = (
            self.find.reveal.clone(),
            self.find.current_at.clone(),
            self.list.clone(),
            self.find.pre_scroll.clone(),
            self.find.pre_holds_current.clone(),
        );
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let tries = reveal.get();
                if tries == 0 {
                    return;
                }
                reveal.set(tries - 1);
                let Some(mut found) = at.get() else {
                    window.refresh();
                    return;
                };
                if in_pre.get() {
                    let frame = pre.bounds();
                    if frame.size.height > px(0.) && (found.top() < frame.top() || found.bottom() > frame.bottom() - px(8.)) {
                        let offset = pre.offset();
                        let shift = found.top() - (frame.top() + frame.size.height / 3.);
                        pre.set_offset(point(offset.x, (offset.y - shift).min(px(0.))));
                        found = Bounds::new(point(found.left(), found.top() - shift), found.size);
                        at.set(Some(found));
                        window.refresh();
                    }
                }
                let (top, bottom) = (bounds.top() + px(48.), bounds.bottom() - px(24.));
                if found.top() < top || found.bottom() > bottom {
                    let shift = found.top() - (bounds.top() + bounds.size.height / 3.);
                    list.scroll_by(shift);
                    at.set(Some(Bounds::new(point(found.left(), found.top() - shift), found.size)));
                    window.refresh();
                }
                reveal.set(0);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    // ---- for the checks ----

    pub fn find_bar_for_test(&self) -> Option<Entity<ChatFindBar>> {
        self.find.bar.clone()
    }

    pub fn find_count_for_test(&self, cx: &App) -> String {
        self.find.bar.as_ref().map(|b| b.read(cx).count.clone()).unwrap_or_default()
    }

    /// The current match: its item key, field and drawn place.
    pub fn find_current_for_test(&self) -> Option<(String, Field, Range<u32>, Option<Bounds<Pixels>>)> {
        let m = self.find.matches.get(self.find.current?)?;
        let key = self.find.index.as_ref()?.items.get(m.item as usize)?.key.clone();
        Some((key, m.field, m.range.clone(), self.find.current_at.get()))
    }

    /// (current index, matches kept, total, searching).
    pub fn find_state_for_test(&self) -> (Option<usize>, usize, usize, bool) {
        (self.find.current, self.find.matches.len(), self.find.total, self.find.searching)
    }

    pub fn find_timings_for_test(&mut self) -> Vec<(f64, f64)> {
        std::mem::take(&mut self.find.timings)
    }

    /// Steps showing their details, and groups showing every step (for the checks).
    pub fn opened_steps_for_test(&self) -> (Vec<String>, Vec<String>) {
        (self.work.steps.iter().cloned().collect(), self.work.groups.iter().cloned().collect())
    }

    /// The timeline's bounds, as last drawn.
    pub fn timeline_bounds_for_test(&self) -> Bounds<Pixels> {
        self.timeline_bounds.get()
    }
}

/// A match's fill, and the current one's: flat, in the warning hue the
/// code find uses, the current one clearly stronger.
fn match_fill(pal: &::ui::Colors) -> Hsla {
    pal.warning.opacity(0.24)
}

fn current_fill(pal: &::ui::Colors) -> Hsla {
    pal.warning.opacity(0.62)
}

/// `text` with `marks` as flat fills (the current one stronger). With
/// `track`, where the current match is drawn is recorded once it is laid
/// out, and whether it sits in a scrolling box.
fn mark_text(
    text: String,
    marks: Vec<(Range<usize>, bool)>,
    pal: ::ui::Colors,
    track: Option<(Rc<Cell<Option<Bounds<Pixels>>>>, Rc<Cell<bool>>, bool)>,
) -> AnyElement {
    let (fill, current_fill) = (match_fill(&pal), current_fill(&pal));
    let len = text.len();
    let valid = |r: &Range<usize>| r.start < r.end && r.end <= len && text.is_char_boundary(r.start) && text.is_char_boundary(r.end);
    let current = marks.iter().find(|(r, c)| *c && valid(r)).map(|(r, _)| r.start);
    let highlights: Vec<(Range<usize>, HighlightStyle)> = marks
        .iter()
        .filter(|(r, _)| valid(r))
        .map(|(r, c)| (r.clone(), HighlightStyle { background_color: Some(if *c { current_fill } else { fill }), ..Default::default() }))
        .collect();
    let styled = StyledText::new(text).with_highlights(highlights);
    let (Some(start), Some((at, in_pre, pre))) = (current, track) else { return styled.into_any_element() };
    let layout = styled.layout().clone();
    in_pre.set(pre);
    // Laid out and placed by the time this (after the text) prepaints.
    let probe = canvas(
        move |_, _, _| {
            if let Some(p) = layout.position_for_index(start) {
                at.set(Some(Bounds::new(p, size(px(2.), layout.line_height()))));
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0();
    div().relative().child(styled).child(probe).into_any_element()
}
