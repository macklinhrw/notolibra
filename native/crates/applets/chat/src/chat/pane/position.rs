//! Where each chat was left (docs/native-chat.md, D9: "The offset is saved
//! per thread"; T3 Code's `rememberTimelinePosition` and
//! `startTimelinePositionRestore`, read at 125b619): the row at the top of
//! the timeline and how far into it, or "at the end", with the folds, steps
//! and groups the reader opened.
//!
//! - Taken when the pane leaves a chat (another chat, a new one, the pane
//!   closing), as the timeline scrolls, and when the chat leaves memory
//!   while shown.
//! - Given back when the chat is shown again, once its rows exist (a chat
//!   being loaded waits for its record): a chat left at its end, or one
//!   that got replies while it was followed, opens at the end and keeps
//!   following; otherwise the row comes back at its offset, found by
//!   identity (the saved index when the row is gone, as T3 falls back to
//!   the scroll offset), and following waits until the reader returns to
//!   the end.
//! - Kept app-wide, so another pane opening the chat finds it too, for the
//!   last 100 chats (T3's cap), and written to `<chat store>/chat-positions.json`
//!   (half a second after scrolling stops, and on leaving), so positions
//!   survive the chat being unloaded and the app restarting. T3 keeps them
//!   in memory only; the pane's chat is saved with the layout here, so the
//!   chat reopened at launch would otherwise always start at its end.

use super::*;
use std::sync::Mutex;

/// A chat's remembered place.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Position {
    /// The top row's identity ([`row_key`]) and index.
    row: String,
    index: usize,
    /// Pixels from the row's top to the timeline's top.
    offset: f32,
    /// Following the end.
    #[serde(rename = "atEnd")]
    at_end: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unfolded: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<String>,
}

/// T3 keeps the last 100 threads' positions.
const KEEP: usize = 100;
const WRITE_DELAY: Duration = Duration::from_millis(500);

/// The remembered positions, oldest first; loaded from the file once.
static POSITIONS: Mutex<Option<Vec<(String, Position)>>> = Mutex::new(None);

fn file() -> PathBuf {
    super::super::store_root().join("chat-positions.json")
}

fn with_positions<T>(f: impl FnOnce(&mut Vec<(String, Position)>) -> T) -> T {
    let mut guard = POSITIONS.lock().unwrap_or_else(|e| e.into_inner());
    let positions =
        guard.get_or_insert_with(|| std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    f(positions)
}

fn remembered(thread: &str) -> Option<Position> {
    with_positions(|all| all.iter().find(|(id, _)| id == thread).map(|(_, p)| p.clone()))
}

/// Keeps `position` for `thread`; whether it changed.
fn remember(thread: &str, position: Position) -> bool {
    with_positions(|all| {
        if all.last().is_some_and(|(id, p)| id == thread && *p == position) {
            return false;
        }
        all.retain(|(id, _)| id != thread);
        all.push((thread.to_owned(), position));
        let excess = all.len().saturating_sub(KEEP);
        all.drain(..excess);
        true
    })
}

fn write() {
    let json = with_positions(|all| serde_json::to_vec(all).unwrap_or_default());
    let file = file();
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
    let _ = std::fs::write(&file, json);
}

/// A deleted chat's place goes (T3 `1c0cc439f`).
pub(super) fn forget_position(thread: &str) {
    let had = with_positions(|all| {
        let before = all.len();
        all.retain(|(id, _)| id != thread);
        all.len() != before
    });
    if had {
        write();
    }
}

/// Whether a place is kept for `thread` (for the checks).
pub fn position_kept_for_test(thread: &str) -> bool {
    remembered(thread).is_some()
}

/// Forgets the positions held in memory, so the next read comes from the
/// file (the checks' app restart).
pub fn forget_positions_for_test() {
    *POSITIONS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A row's identity across rebuilds.
fn row_key(row: &Row) -> String {
    match row {
        Row::User(id) => format!("user:{id}"),
        Row::Assistant(id, chunk) => format!("assistant:{id}:{chunk}"),
        Row::Work(ids, _) => format!("work:{}", ids.first().map(String::as_str).unwrap_or("")),
        Row::Working => "working".into(),
        Row::Thinking => "thinking".into(),
        Row::Fold { turn, .. } => format!("fold:{turn}"),
        Row::Compaction(id, _) => format!("compaction:{id}"),
        Row::Divider(id, _) => format!("divider:{id}"),
        Row::Changes(turn, _) => format!("changes:{turn}"),
        Row::Visual { visual, .. } => format!("visual:{visual}"),
        Row::Proposal { proposal, .. } => format!("proposal:{proposal}"),
        Row::Foot(_) => "foot".into(),
    }
}

/// The pane's side: the place waiting for the shown chat's rows.
#[derive(Default)]
pub(super) struct Restore {
    pending: Option<Position>,
    writing: Option<Task<()>>,
}

impl ChatPane {
    /// Where the shown chat is now; None before its rows exist or while
    /// its place is still to be given back.
    fn current_position(&self) -> Option<Position> {
        if self.thread.is_none() || self.rows.is_empty() || self.position.pending.is_some() {
            return None;
        }
        let top = self.list.logical_scroll_top();
        // The list's own state: `at_end` can lag a scroll made in code.
        let at_end = self.list.is_following_tail() || top.item_ix >= self.rows.len();
        let sorted = |set: &std::collections::HashSet<String>| {
            let mut list: Vec<String> = set.iter().cloned().collect();
            list.sort();
            list
        };
        Some(Position {
            row: self.rows.get(top.item_ix).map(row_key).unwrap_or_default(),
            index: top.item_ix,
            offset: f32::from(top.offset_in_item),
            at_end,
            unfolded: sorted(&self.work.unfolded),
            steps: sorted(&self.work.steps),
            groups: sorted(&self.work.groups),
        })
    }

    /// Leaving the shown chat (or the pane closing): its place is kept and written.
    pub(super) fn leave_position(&mut self) {
        let Some(thread) = self.thread.clone() else { return };
        if let Some(position) = self.current_position() {
            remember(&thread, position);
        }
        self.position.writing = None;
        write();
    }

    /// The timeline scrolled: its place is kept, written once it stops.
    pub(super) fn position_scrolled(&mut self, cx: &mut Context<Self>) {
        let (Some(thread), Some(position)) = (self.thread.clone(), self.current_position()) else { return };
        if remember(&thread, position) {
            self.position.writing = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
                cx.background_executor().timer(WRITE_DELAY).await;
                let _ = this.update(cx, |this, _| {
                    this.position.writing = None;
                    write();
                });
            }));
        }
    }

    /// The chat now shown: its place waits for its rows, and the folds,
    /// steps and groups it had open open again.
    pub(super) fn recall_position(&mut self) {
        self.position.pending = None;
        let Some(thread) = self.thread.clone() else { return };
        let Some(position) = remembered(&thread) else { return };
        self.work.unfolded = position.unfolded.iter().cloned().collect();
        self.work.steps = position.steps.iter().cloned().collect();
        self.work.groups = position.groups.iter().cloned().collect();
        self.position.pending = Some(position);
    }

    /// Before the rows are derived again: a shown chat that left memory
    /// (unloaded) keeps its place for when it comes back.
    pub(super) fn hold_position(&mut self, cx: &App) {
        if self.position.pending.is_none() && !self.rows.is_empty() && self.record(cx).is_none() {
            if let (Some(thread), Some(position)) = (self.thread.clone(), self.current_position()) {
                remember(&thread, position.clone());
                self.position.pending = Some(position);
            }
        }
    }

    /// After the rows are derived: the remembered place, once there are rows.
    pub(super) fn apply_position(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        let Some(position) = self.position.pending.take() else { return };
        if position.at_end {
            self.list.set_follow_mode(FollowMode::Tail);
            self.at_end = true;
            return;
        }
        let index = self.rows.iter().position(|row| row_key(row) == position.row).unwrap_or(position.index.min(self.rows.len() - 1));
        // Following lets go until the reader is back at the end.
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to(ListOffset { item_ix: index, offset_in_item: px(position.offset.max(0.)) });
        self.at_end = false;
    }

    /// The timeline's top row and offset, and whether it follows the end (for the checks).
    pub fn scroll_place_for_test(&self) -> (usize, f32, bool) {
        let top = self.list.logical_scroll_top();
        (top.item_ix, f32::from(top.offset_in_item), self.list.is_following_tail())
    }
}
