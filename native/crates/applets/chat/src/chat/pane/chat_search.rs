//! The chat list's search across messages (T3 Code's thread search with
//! message matches, `bb7783e29`; behaviour only): typing in the list's
//! search filters chats by title and preview as before, and below them,
//! under "Messages", lists chats whose messages match, each with a snippet
//! (the match marked) from its best message. The search runs on the
//! vault's index thread (`chat_store::search`), 60 ms after typing stops,
//! a newer one replacing it; chats not in memory are searched too.
//! Choosing a result opens the chat at that message with Find in chat
//! marking the words.

use super::*;
use chat_store::search::{SearchHit, SearchResults};
use std::time::Instant;

/// Typing waits this long before searching.
const TYPING: Duration = Duration::from_millis(60);
/// While the index is still reading the store, the search runs again this often.
const AGAIN: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct ListSearch {
    /// The query searched (or being searched), and what came back.
    query: String,
    results: Option<SearchResults>,
    /// The index's generation the results came from.
    generation: u64,
    task: Option<Task<()>>,
    /// Where each result was drawn (the checks click them).
    rows: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Key to results (ms), and the index's own time, for the checks.
    pub timings: Vec<(f64, f64)>,
}

impl ChatPane {
    /// Keeps the message search in step with the list's query (called as the list draws).
    pub(super) fn sync_message_search(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = query.trim().to_owned();
        if query.is_empty() {
            if !self.list_search.query.is_empty() || self.list_search.results.is_some() {
                self.list_search = ListSearch { timings: std::mem::take(&mut self.list_search.timings), ..Default::default() };
            }
            return;
        }
        let Some(index) = crate::chat::search::index(&self.vault, cx) else { return };
        let stale = self.list_search.results.as_ref().is_some_and(|r| r.indexing) || index.generation() != self.list_search.generation;
        if query == self.list_search.query && (self.list_search.task.is_some() || !stale) {
            return;
        }
        let typed = query != self.list_search.query;
        self.list_search.query = query.clone();
        let wait = if typed { TYPING } else { AGAIN };
        let started = Instant::now();
        self.list_search.task = Some(cx.spawn(async move |this: WeakEntity<ChatPane>, cx: &mut AsyncApp| {
            cx.background_executor().timer(wait).await;
            let (tx, rx) = futures::channel::oneshot::channel();
            let generation = index.generation();
            index.query("chat-list", &query, chat_store::search::RESULT_LIMIT, move |results| {
                let _ = tx.send(results);
            });
            // A newer search replaced this one: nothing comes back.
            let Ok(results) = rx.await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.list_search.query != results.query {
                    return;
                }
                this.list_search.timings.push((started.elapsed().as_secs_f64() * 1000. - wait.as_secs_f64() * 1000., results.millis));
                this.list_search.generation = if results.indexing { 0 } else { generation };
                this.list_search.results = Some(results);
                this.list_search.task = None;
                cx.notify();
            });
        }));
    }

    /// Message results for chats the list doesn't show already.
    fn message_hits(&self, shown: &std::collections::HashSet<String>) -> Vec<SearchHit> {
        let Some(results) = &self.list_search.results else { return Vec::new() };
        results.hits.iter().filter(|h| h.message.is_some() && !shown.contains(&h.thread)).cloned().collect()
    }

    /// Whether "Messages" has anything to show (the list then sizes to its rows).
    pub(super) fn message_hits_shown(&self, shown: &std::collections::HashSet<String>) -> bool {
        !self.list_search.query.is_empty()
            && (!self.message_hits(shown).is_empty() || self.list_search.results.as_ref().is_none_or(|r| r.indexing))
    }

    /// "Messages": a row per chat with its best message's snippet.
    pub(super) fn render_message_hits(
        &self,
        shown: &std::collections::HashSet<String>,
        pal: ::ui::Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.list_search.query.is_empty() {
            return None;
        }
        let hits = self.message_hits(shown);
        let indexing = self.list_search.results.as_ref().is_none_or(|r| r.indexing);
        if hits.is_empty() && !indexing {
            return None;
        }
        self.list_search.rows.borrow_mut().clear();
        let now = now_ms();
        let mut column = div().id("chat-search-hits").flex().flex_col().gap(px(1.)).mx(px(8.)).pb(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(24.))
                .px(px(8.))
                .text_style(::ui::Type::Small)
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.muted_foreground)
                .child("Messages")
                .child(div().flex_1().h(px(1.)).bg(pal.border.opacity(0.6)))
                .when(indexing, |d| d.child(div().text_style(::ui::Type::Caption).child("Searching…"))),
        );
        let fill = pal.warning.opacity(0.24);
        for hit in hits {
            let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> =
                hit.highlights.iter().map(|r| (r.clone(), HighlightStyle { background_color: Some(fill), ..Default::default() })).collect();
            let who = if hit.role == Some(Role::User) { "You" } else { "Reply" };
            let more = if hit.hits > 1 { format!(" · {} messages", hit.hits) } else { String::new() };
            let (rows, key) = (self.list_search.rows.clone(), hit.thread.clone());
            let chosen = hit.clone();
            column = column.child(
                div()
                    .id(SharedString::from(format!("chat-search-hit-{}", hit.thread)))
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.foreground.opacity(0.08)))
                    .when(self.thread.as_deref() == Some(hit.thread.as_str()), |d| d.bg(pal.foreground.opacity(0.11)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_style(::ui::Type::Small)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(pal.foreground)
                                    .child(hit.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_style(::ui::Type::Caption)
                                    .tabular_nums()
                                    .text_color(pal.muted_foreground)
                                    .child(chat_model::lifecycle::short_time(hit.at, now)),
                            ),
                    )
                    .child(
                        div()
                            .text_style(::ui::Type::Small)
                            .text_color(pal.muted_foreground)
                            .line_clamp(2)
                            .child(StyledText::new(hit.snippet.clone()).with_highlights(highlights)),
                    )
                    .child(
                        div().text_style(::ui::Type::Caption).text_color(pal.muted_foreground.opacity(0.8)).child(format!("{who}{more}")),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                rows.borrow_mut().insert(key.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_search_hit(&chosen, window, cx))),
            );
        }
        Some(column.into_any_element())
    }

    /// A result chosen: its chat, at the message, the words marked.
    fn open_search_hit(&mut self, hit: &SearchHit, window: &mut Window, cx: &mut Context<Self>) {
        let mark = self.list_search.query.clone();
        self.chats.drawer_open = false;
        self.reveal(&hit.thread, hit.message.clone(), Some(mark), cx);
        let _ = window;
    }

    /// The message results as the list shows them: (chat, message, snippet) (for the checks).
    pub fn message_hits_for_test(&self) -> Vec<(String, Option<String>, String)> {
        let shown: std::collections::HashSet<String> = Default::default();
        let mut hits: Vec<(String, Option<String>, String)> = self
            .list_search
            .results
            .as_ref()
            .map(|r| r.hits.iter().map(|h| (h.thread.clone(), h.message.clone(), h.snippet.clone())).collect())
            .unwrap_or_default();
        hits.retain(|(id, ..)| !shown.contains(id));
        hits
    }

    /// Whether the message search has answered the list's query.
    pub fn message_search_settled(&self) -> bool {
        self.list_search.task.is_none()
            && self.list_search.results.as_ref().is_some_and(|r| !r.indexing && r.query == self.list_search.query)
    }

    /// Where result `thread` was drawn (for the checks).
    pub fn message_hit_bounds(&self, thread: &str) -> Option<Bounds<Pixels>> {
        self.list_search.rows.borrow().get(thread).copied()
    }

    pub fn message_search_timings_for_test(&mut self) -> Vec<(f64, f64)> {
        std::mem::take(&mut self.list_search.timings)
    }
}
