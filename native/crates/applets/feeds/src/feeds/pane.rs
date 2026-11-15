//! The Feeds applet's pane (`src/feeds/FeedsPane.tsx`, `feeds.css`):
//!
//! - **Sidebar:** Discover, All articles, Starred, the feeds and their
//!   folders (which collapse and act as views) with unread counts, a spinner
//!   while fetching and a warning when a feed fails; each feed's ⋯ menu
//!   (Refresh, Mark all as read, Open website, Unsubscribe with a
//!   confirmation); the Subscriptions note.
//! - **List:** Unread or All, newest first: the feed, time, title, a short
//!   summary and a thumbnail. An article read in an unread view stays listed
//!   until the view changes. Mark all as read, with Undo.
//! - **Reader:** the article in the note editor's Reading view, in the note
//!   typography (`super::reader`), with Star, Mark as read/unread, Save as
//!   note (then Open note) and Open original.
//! - **Keys:** `j`/`k` or ↓/↑ move and open, `s` stars, `m` toggles read,
//!   `o` or `v` opens the original, `⇧A` marks all read, `r` refreshes.
//! - **Widths:** under 1000 px the list and the reader show in turn, with
//!   Back; under 700 px the sidebar is an overlay.
//!
//! The pane's state (`view`, `feed`, `folder`, `article`, `filter`, `nav`)
//! is the workspace's, so a reloaded or moved tab comes back where it was.
//! Queries run against the service's memory (a few hundred items, well
//! under a millisecond); articles and saving run off the UI thread.

use super::discover::{Discover, DiscoverEvent, error_line};
use super::images::Images;
use super::reader::ReaderHeader;
use super::store::Feeds;
use super::{FeedsEvent, ago, host, long_time};
use crate::editor::{EditorEvent, NoteEditor, ViewMode};
use crate::icons;
use ::feeds::service::{Article, FeedStatus, Filter, ListItem, ListResult, Mark, Query};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Map, Value};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    All,
    Discover,
    Starred,
    Feed(String),
    Folder(String),
}

/// `readView`.
fn read_view(state: &Map<String, Value>) -> View {
    let text = |key: &str| state.get(key).and_then(Value::as_str).map(str::to_owned);
    match text("view").as_deref() {
        Some("starred") => View::Starred,
        Some("discover") => View::Discover,
        Some("feed") if text("feed").is_some() => View::Feed(text("feed").unwrap()),
        Some("folder") if text("folder").is_some() => View::Folder(text("folder").unwrap()),
        _ => View::All,
    }
}

/// `viewState`: the view's keys, the article cleared.
fn view_state(view: &View) -> Map<String, Value> {
    let mut map = Map::new();
    let (kind, feed, folder) = match view {
        View::All => ("all", None, None),
        View::Discover => ("discover", None, None),
        View::Starred => ("starred", None, None),
        View::Feed(url) => ("feed", Some(url.clone()), None),
        View::Folder(name) => ("folder", None, Some(name.clone())),
    };
    map.insert("view".into(), kind.into());
    map.insert("feed".into(), feed.map_or(Value::Null, Value::String));
    map.insert("folder".into(), folder.map_or(Value::Null, Value::String));
    map.insert("article".into(), Value::Null);
    map
}

#[derive(Clone, Debug)]
enum NoticeAction {
    Undo(Vec<String>),
    Open(String),
}

struct Notice {
    text: String,
    action: Option<NoticeAction>,
}

struct Menu {
    url: String,
    confirming: bool,
    at: Point<Pixels>,
}

pub struct FeedsPane {
    feeds: Entity<Feeds>,
    images: Entity<Images>,
    discover: Entity<Discover>,
    editor: Entity<NoteEditor>,
    header: Entity<ReaderHeader>,
    pub focus_handle: FocusHandle,
    state: Map<String, Value>,
    result: Option<ListResult>,
    shown_query: Option<Query>,
    keep: HashSet<String>,
    listed: Option<u64>,
    list: ListState,
    article: Option<Article>,
    asked: Option<String>,
    reader_key: Option<String>,
    notice: Option<Notice>,
    notice_timer: Option<Task<()>>,
    collapsed: HashSet<String>,
    overlay: bool,
    width: Rc<Cell<f32>>,
    laid_out: (bool, bool),
    menu: Option<Menu>,
    was_empty: bool,
    /// Renders, for verification runs (idle panes don't redraw).
    pub renders: u64,
    _ticker: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FeedsEvent> for FeedsPane {}

impl FeedsPane {
    /// The reader's header, which plays podcast episodes (the ribbon's Audio panel's Show).
    pub fn header_id(&self) -> EntityId {
        self.header.entity_id()
    }

    pub fn new(state: &Map<String, Value>, window: &mut Window, cx: &mut Context<Self>) -> FeedsPane {
        let feeds = Feeds::get(cx);
        let images = Images::get(cx);
        let discover = cx.new(|cx| Discover::new(feeds.clone(), window, cx));
        let header = cx.new(|_| ReaderHeader::new());
        let vault = feeds.read(cx).vault.clone();
        let folder = ::feeds::subscriptions::folder_of(&crate::appearance::settings(cx).feeds_folder);
        let editor = cx.new(|cx| {
            let mut editor = NoteEditor::new(String::new(), cx);
            editor.set_mode(ViewMode::Reading, cx);
            editor.set_header(Some(header.clone().into()), cx);
            editor.set_media_source(vault, format!("{folder}/Article.md"));
            editor
        });
        let subscriptions = vec![
            cx.observe(&feeds, |this: &mut Self, _, cx| {
                this.relist(cx);
                cx.notify();
            }),
            cx.observe(&images, |_, _, cx| cx.notify()),
            cx.subscribe(&editor, |_, _, event: &EditorEvent, cx| {
                if let EditorEvent::OpenLink { target, .. } = event
                    && super::is_external(target)
                {
                    cx.emit(FeedsEvent::OpenUrl(target.clone()));
                }
            }),
            cx.subscribe(&header, |_, _, event: &FeedsEvent, cx| cx.emit(event.clone())),
            cx.subscribe(&discover, |_, _, event: &FeedsEvent, cx| cx.emit(event.clone())),
            cx.subscribe(&discover, |this: &mut Self, _, event: &DiscoverEvent, cx| match event {
                DiscoverEvent::OpenFeed(url) => this.choose(View::Feed(url.clone()), cx),
            }),
        ];
        // Times in the list say "5m ago": once a minute they move on.
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let mut pane = FeedsPane {
            feeds,
            images,
            discover,
            editor,
            header,
            focus_handle: cx.focus_handle(),
            state: state.clone(),
            result: None,
            shown_query: None,
            keep: HashSet::new(),
            listed: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            article: None,
            asked: None,
            reader_key: None,
            notice: None,
            notice_timer: None,
            collapsed: HashSet::new(),
            overlay: false,
            width: Rc::new(Cell::new(1200.)),
            laid_out: (false, false),
            menu: None,
            was_empty: false,
            renders: 0,
            _ticker: ticker,
            _subscriptions: subscriptions,
        };
        pane.relist(cx);
        pane
    }

    /// `openTool`'s state for a pane already open.
    pub fn set_state(&mut self, state: &Map<String, Value>, cx: &mut Context<Self>) {
        for (key, value) in state {
            self.state.insert(key.clone(), value.clone());
        }
        self.relist(cx);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.view() == View::Discover || self.empty(cx) {
            self.discover.update(cx, |discover, cx| discover.focus(window, cx));
        } else {
            window.focus(&self.focus_handle, cx);
        }
    }

    fn view(&self) -> View {
        read_view(&self.state)
    }

    fn empty(&self, cx: &App) -> bool {
        let feeds = self.feeds.read(cx);
        feeds.ready && feeds.parsed.subscriptions.is_empty()
    }

    fn filter(&self) -> Filter {
        if self.view() == View::Starred {
            Filter::Starred
        } else if self.state.get("filter").and_then(Value::as_str) == Some("all") {
            Filter::All
        } else {
            Filter::Unread
        }
    }

    fn folder_feeds(&self, name: &str, cx: &App) -> Vec<String> {
        self.feeds.read(cx).parsed.subscriptions.iter().filter(|s| s.folder == name).map(|s| s.url.clone()).collect()
    }

    fn query(&self, cx: &App) -> Query {
        let feeds = match self.view() {
            View::Feed(url) => Some(vec![url]),
            View::Folder(name) => Some(self.folder_feeds(&name, cx)),
            _ => None,
        };
        Query { feeds, filter: self.filter(), limit: None }
    }

    fn selected(&self) -> Option<String> {
        self.state.get("article").and_then(Value::as_str).map(str::to_owned)
    }

    /// Saves keys of the pane's state, as `panes.patch` does.
    fn patch(&mut self, patch: Map<String, Value>, cx: &mut Context<Self>) {
        for (key, value) in &patch {
            self.state.insert(key.clone(), value.clone());
        }
        cx.emit(FeedsEvent::State(patch));
        self.relist(cx);
        cx.notify();
    }

    fn choose(&mut self, view: View, cx: &mut Context<Self>) {
        if self.laid_out.0 {
            self.overlay = false;
        }
        self.menu = None;
        self.patch(view_state(&view), cx);
    }

    /// The list query again (`useFeedList`): after fetches and marks, or a
    /// new view. In the same unread view, articles read here stay listed.
    fn relist(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let feeds = self.feeds.read(cx);
        let generation = feeds.generation;
        let Some(service) = feeds.service.clone() else { return };
        let same_view = self.shown_query.as_ref() == Some(&query);
        if same_view && self.listed == Some(generation) {
            return;
        }
        if !same_view {
            self.keep.clear();
        }
        let mut next = service.list(&query);
        if same_view
            && query.filter == Filter::Unread
            && !self.keep.is_empty()
            && let Some(previous) = &self.result
        {
            let present: HashSet<String> = next.items.iter().map(|i| i.key.clone()).collect();
            let kept: Vec<ListItem> = previous
                .items
                .iter()
                .filter(|i| self.keep.contains(&i.key) && !present.contains(&i.key))
                .map(|i| ListItem { read: true, ..i.clone() })
                .collect();
            if !kept.is_empty() {
                next.items.extend(kept);
                next.items.sort_by(|a, b| b.time().cmp(&a.time()).then_with(|| a.key.cmp(&b.key)));
            }
        }
        let count = next.items.len();
        let changed = self.result.as_ref().is_none_or(|r| r.items.len() != count || r.items.iter().zip(&next.items).any(|(a, b)| a != b));
        self.result = Some(next);
        self.shown_query = Some(query);
        self.listed = Some(generation);
        if changed {
            self.list.reset(count);
        }
        self.load_article(cx);
    }

    /// The selected article, loaded off the UI thread with its Markdown.
    fn load_article(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selected() else {
            self.article = None;
            self.asked = None;
            return;
        };
        if self.asked.as_deref() == Some(key.as_str()) {
            return;
        }
        self.asked = Some(key.clone());
        Feeds::with_service(
            &self.feeds,
            move |service| service.article(&key),
            |this: &mut FeedsPane, answer, cx| {
                match answer {
                    Ok(article) if this.selected().as_deref() == Some(article.item.key.as_str()) => this.article = Some(article),
                    Ok(_) => {}
                    Err(error) => {
                        this.article = None;
                        this.show_notice(error, None, cx);
                    }
                }
                this.sync_reader(cx);
                cx.notify();
            },
            cx,
        );
    }

    /// The article shown, with the list's marks over it.
    fn shown(&self) -> Option<Article> {
        let key = self.selected()?;
        let article = self.article.as_ref().filter(|a| a.item.key == key)?;
        let mut shown = article.clone();
        if let Some(listed) = self.result.as_ref().and_then(|r| r.items.iter().find(|i| i.key == key)) {
            shown.item.read = listed.read;
            shown.item.starred = listed.starred;
            shown.item.saved = listed.saved.clone();
        }
        Some(shown)
    }

    fn status(&self, url: &str) -> Option<&FeedStatus> {
        self.result.as_ref()?.feeds.iter().find(|f| f.url == url)
    }

    /// Puts the shown article in the reader (its text once per article).
    fn sync_reader(&mut self, cx: &mut Context<Self>) {
        let Some(article) = self.shown() else { return };
        if self.reader_key.as_deref() == Some(article.item.key.as_str()) {
            return;
        }
        self.reader_key = Some(article.item.key.clone());
        let feed_title = self.status(&article.item.feed).map(|f| f.title.clone());
        let source = [feed_title, article.item.author.clone(), article.item.published.map(long_time)]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let audio = article.media.as_ref().map(|m| m.url.clone());
        let (title, link) = (article.item.title.clone(), article.item.link.clone());
        self.header.update(cx, |header, cx| header.show(source, title, link.clone(), audio, cx));
        let text = ::feeds::article::ArticleText {
            title: &article.item.title,
            link: article.item.link.as_deref(),
            author: None,
            published: None,
            content: article.content.as_deref(),
            summary: &article.item.summary,
            media: None,
        };
        let mut markdown = ::feeds::article::reader_markdown(&text);
        if !::feeds::article::has_content(article.content.as_deref(), article.item.link.as_deref())
            && let Some(link) = &link
        {
            markdown.push_str(&format!("\n\n[Read on {}]({link})", host(Some(link))));
        }
        self.editor.update(cx, |editor, cx| editor.set_text(markdown, cx));
    }

    /// Marks show at once; unread counts follow the listed articles whose
    /// read state changes (`setLocal`).
    fn set_local(&mut self, keys: &[String], read: Option<bool>, starred: Option<bool>, saved: Option<Option<String>>) {
        let Some(result) = &mut self.result else { return };
        let mut delta: HashMap<String, i64> = HashMap::new();
        for item in result.items.iter_mut().filter(|i| keys.contains(&i.key)) {
            if let Some(read) = read {
                if item.read != read {
                    *delta.entry(item.feed.clone()).or_default() += if read { -1 } else { 1 };
                }
                item.read = read;
            }
            if let Some(starred) = starred {
                item.starred = starred;
            }
            if let Some(saved) = &saved {
                item.saved = saved.clone();
            }
        }
        for feed in &mut result.feeds {
            if let Some(change) = delta.get(&feed.url) {
                feed.unread = (feed.unread as i64 + change).max(0) as usize;
            }
        }
        if let Some(article) = &mut self.article
            && keys.contains(&article.item.key)
        {
            if let Some(read) = read {
                article.item.read = read;
            }
            if let Some(starred) = starred {
                article.item.starred = starred;
            }
        }
    }

    fn mark(&mut self, keys: Vec<String>, change: Mark, cx: &mut Context<Self>) {
        if keys.is_empty() {
            return;
        }
        self.set_local(&keys, change.read, change.starred, change.saved.clone());
        Feeds::with_service(&self.feeds, move |service| service.mark(&keys, &change), |_: &mut FeedsPane, (), _| {}, cx);
        cx.notify();
    }

    /// Opening an article marks it read; it stays in an unread view.
    fn open(&mut self, item: &ListItem, cx: &mut Context<Self>) {
        if !item.read {
            self.keep.insert(item.key.clone());
            self.mark(vec![item.key.clone()], Mark { read: Some(true), ..Default::default() }, cx);
        }
        let mut patch = Map::new();
        patch.insert("article".into(), item.key.clone().into());
        self.patch(patch, cx);
    }

    /// `j`/`k`: the next or previous article, opened; the keyboard stays here.
    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.result.as_ref().map(|r| r.items.clone()).unwrap_or_default();
        if items.is_empty() {
            return;
        }
        let index = self.selected().and_then(|key| items.iter().position(|i| i.key == key));
        let next = match index {
            None => 0,
            Some(index) => (index as isize + delta).clamp(0, items.len() as isize - 1) as usize,
        };
        let item = items[next].clone();
        self.open(&item, cx);
        self.list.scroll_to_reveal_item(next);
        window.focus(&self.focus_handle, cx);
    }

    fn open_external(&mut self, url: &str, cx: &mut Context<Self>) {
        cx.emit(FeedsEvent::OpenUrl(url.to_owned()));
    }

    fn view_feeds(&self, cx: &App) -> Option<Vec<String>> {
        match self.view() {
            View::Feed(url) => Some(vec![url]),
            View::Folder(name) => Some(self.folder_feeds(&name, cx)),
            _ => None,
        }
    }

    /// Mark all as read, with Undo.
    fn mark_all(&mut self, feeds: Option<Vec<String>>, notice: bool, cx: &mut Context<Self>) {
        let now = ::feeds::service::now_ms();
        Feeds::with_service(
            &self.feeds,
            move |service| service.mark_all(feeds.as_deref(), now),
            move |this: &mut FeedsPane, keys: Vec<String>, cx| {
                this.set_local(&keys, Some(true), None, None);
                if notice && !keys.is_empty() {
                    let text = format!("Marked {} {} as read", keys.len(), if keys.len() == 1 { "article" } else { "articles" });
                    this.show_notice(text, Some(NoticeAction::Undo(keys)), cx);
                }
                cx.notify();
            },
            cx,
        );
    }

    fn refresh(&mut self, urls: Option<Vec<String>>, cx: &mut Context<Self>) {
        Feeds::refresh(&self.feeds, urls, cx);
    }

    fn show_notice(&mut self, text: String, action: Option<NoticeAction>, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text, action });
        self.notice_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(7)).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Save as note: the article in a folder named after its feed.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.shown() else { return };
        let feed = self.status(&shown.item.feed).map(|f| f.title.clone()).unwrap_or_else(|| host(shown.item.link.as_deref()));
        let vault = self.feeds.read(cx).vault.clone();
        let folder = ::feeds::subscriptions::folder_of(&crate::appearance::settings(cx).feeds_folder);
        let now = chrono::Local::now().naive_local();
        let task = cx.background_executor().spawn(async move {
            let item = &shown.item;
            let note = ::feeds::article::article_note(
                &::feeds::article::ArticleText {
                    title: &item.title,
                    link: item.link.as_deref(),
                    author: item.author.as_deref(),
                    published: item.published,
                    content: shown.content.as_deref(),
                    summary: &item.summary,
                    media: shown.media.as_ref(),
                },
                &feed,
            );
            let folder_name = ::feeds::article::article_name(&feed);
            if folder_name.is_empty() {
                return Err("The feed needs a valid folder name.".to_owned());
            }
            let name = ::feeds::article::article_name(&item.title);
            let title = if name.is_empty() { "Untitled article".to_owned() } else { name };
            let folder = if folder.is_empty() { folder_name } else { format!("{folder}/{folder_name}") };
            let created = crate::kind_notes::create(&vault, &folder, &title, &note, now, crate::kind_notes::Taken::Number)?;
            crate::index::of(&vault).touched([created.path.clone()]);
            Ok((item.key.clone(), created.path))
        });
        cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok((key, path)) => {
                    this.mark(vec![key], Mark { saved: Some(Some(path.clone())), ..Default::default() }, cx);
                    this.show_notice(format!("Saved to {path}"), Some(NoticeAction::Open(path)), cx);
                }
                Err(error) => this.show_notice(error, None, cx),
            });
        })
        .detach();
    }

    /// The applet's keys, unless a field has the keyboard (`onKeyDown`).
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return;
        }
        if self.discover.read(cx).typing(window, cx) {
            return;
        }
        let in_reader = self.editor.read(cx).focus_handle(cx).contains_focused(window, cx);
        let shown = self.shown();
        let key = keystroke.key.as_str();
        match key {
            "j" if !m.shift => self.step(1, window, cx),
            "down" if !in_reader => self.step(1, window, cx),
            "k" if !m.shift => self.step(-1, window, cx),
            "up" if !in_reader => self.step(-1, window, cx),
            "s" if !m.shift && shown.is_some() => {
                let shown = shown.unwrap();
                self.mark(vec![shown.item.key], Mark { starred: Some(!shown.item.starred), ..Default::default() }, cx);
            }
            "m" if !m.shift && shown.is_some() => {
                let shown = shown.unwrap();
                self.mark(vec![shown.item.key], Mark { read: Some(!shown.item.read), ..Default::default() }, cx);
            }
            "o" | "v" if !m.shift && shown.as_ref().is_some_and(|s| s.item.link.is_some()) => {
                let link = shown.unwrap().item.link.unwrap();
                self.open_external(&link, cx);
            }
            "a" if m.shift => {
                let feeds = self.view_feeds(cx);
                self.mark_all(feeds, true, cx);
            }
            "r" if !m.shift => self.refresh(None, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // ——— Verification hooks ———

    pub fn titles_for_test(&self) -> Vec<String> {
        self.result.as_ref().map(|r| r.items.iter().map(|i| i.title.clone()).collect()).unwrap_or_default()
    }

    pub fn items_for_test(&self) -> Vec<ListItem> {
        self.result.as_ref().map(|r| r.items.clone()).unwrap_or_default()
    }

    pub fn feeds_for_test(&self) -> Vec<FeedStatus> {
        self.result.as_ref().map(|r| r.feeds.clone()).unwrap_or_default()
    }

    pub fn shown_for_test(&self) -> Option<Article> {
        self.shown()
    }

    pub fn reader_text_for_test(&self, cx: &App) -> String {
        self.editor.read(cx).text().to_owned()
    }

    pub fn header_for_test(&self, cx: &App) -> (String, String, Option<String>, bool) {
        let header = self.header.read(cx);
        (header.source.clone(), header.title.clone(), header.audio.clone(), header.playing())
    }

    pub fn notice_for_test(&self) -> Option<String> {
        self.notice.as_ref().map(|n| n.text.clone())
    }

    pub fn view_for_test(&self) -> View {
        self.view()
    }

    pub fn discover(&self) -> Entity<Discover> {
        self.discover.clone()
    }

    pub fn layout_for_test(&self) -> (bool, bool) {
        self.laid_out
    }

    pub fn choose_for_test(&mut self, view: View, cx: &mut Context<Self>) {
        self.choose(view, cx);
    }

    pub fn open_for_test(&mut self, title: &str, cx: &mut Context<Self>) -> bool {
        let Some(item) = self.result.as_ref().and_then(|r| r.items.iter().find(|i| i.title == title)).cloned() else { return false };
        self.open(&item, cx);
        true
    }

    pub fn set_filter_for_test(&mut self, filter: &str, cx: &mut Context<Self>) {
        let mut patch = Map::new();
        patch.insert("filter".into(), filter.into());
        patch.insert("article".into(), Value::Null);
        self.patch(patch, cx);
    }

    pub fn save_for_test(&mut self, cx: &mut Context<Self>) {
        self.save(cx);
    }

    pub fn mark_all_for_test(&mut self, cx: &mut Context<Self>) {
        let feeds = self.view_feeds(cx);
        self.mark_all(feeds, true, cx);
    }

    pub fn notice_action_for_test(&mut self, cx: &mut Context<Self>) {
        self.run_notice(cx);
    }

    pub fn refresh_for_test(&mut self, cx: &mut Context<Self>) {
        self.refresh(None, cx);
    }

    pub fn unsubscribe_for_test(&mut self, url: &str, cx: &mut Context<Self>) {
        self.unsubscribe(url, cx);
    }

    pub fn back_for_test(&mut self, cx: &mut Context<Self>) {
        let mut patch = Map::new();
        patch.insert("article".into(), Value::Null);
        self.patch(patch, cx);
    }

    fn run_notice(&mut self, cx: &mut Context<Self>) {
        let Some(notice) = self.notice.take() else { return };
        match notice.action {
            Some(NoticeAction::Undo(keys)) => self.mark(keys, Mark { read: Some(false), ..Default::default() }, cx),
            Some(NoticeAction::Open(path)) => cx.emit(FeedsEvent::OpenNote(path)),
            None => {}
        }
        cx.notify();
    }

    fn unsubscribe(&mut self, url: &str, cx: &mut Context<Self>) {
        let outcome = self.feeds.update(cx, |feeds, cx| feeds.remove(url, cx));
        if let Err(error) = outcome {
            self.show_notice(error, None, cx);
        }
        if self.view() == View::Feed(url.to_owned()) {
            self.choose(View::All, cx);
        }
    }

    // ——— Drawing ———

    fn feed_icon(&mut self, url: &str, title: &str, link: Option<&str>, cx: &mut Context<Self>) -> Div {
        let site = link.unwrap_or(url);
        let origin = url::Url::parse(site).ok().map(|u| u.origin().ascii_serialization()).filter(|o| o != "null");
        let favicon = origin.map(|o| format!("{o}/favicon.ico"));
        let image = favicon.as_ref().and_then(|f| self.images.update(cx, |images, cx| images.image(f, 32, cx)));
        let letter = title.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
        let hue = url.encode_utf16().fold(0u32, |sum, unit| (sum * 31 + unit as u32) % 360);
        let pal = *::ui::colors(cx);
        div().flex_none().size(px(16.)).rounded(px(4.)).overflow_hidden().flex().items_center().justify_center().map(|d| match image {
            Some(image) => d.bg(pal.background).child(img(ImageSource::Render(image)).size(px(16.)).object_fit(ObjectFit::Contain)),
            None => d
                .bg(hsla(hue as f32 / 360., 0.45, 0.32, 1.))
                .text_color(gpui_kit::white())
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .child(letter),
        })
    }

    fn nav_row(&self, id: SharedString, active: bool, nested: bool, pal: ::ui::Colors) -> Stateful<Div> {
        div().id(id).group("feeds-nav-row").flex().items_center().rounded(px(6.)).when(nested, |d| d.pl(px(18.))).map(|d| {
            if active {
                d.bg(pal.selected).text_color(pal.selected_foreground)
            } else {
                d.hover(move |s| s.bg(pal.list_hover).text_color(pal.list_hover_foreground))
            }
        })
    }

    fn nav_item(&self, icon: Option<Div>, title: impl Into<SharedString>, trailing: Option<AnyElement>) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(5.))
            .cursor_pointer()
            .children(icon)
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title.into()))
            .children(trailing)
    }

    fn count(&self, count: usize, active: bool, pal: ::ui::Colors) -> Option<AnyElement> {
        (count > 0).then(|| {
            div()
                .flex_none()
                .text_size(px(11.5))
                .font_features(::ui::tabular())
                .text_color(if active { pal.selected_foreground } else { pal.muted_foreground })
                .child(count.to_string())
                .into_any_element()
        })
    }

    fn render_feed_row(&mut self, url: &str, nested: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let subscription_title = self.feeds.read(cx).parsed.subscriptions.iter().find(|s| s.url == url).map(|s| s.title.clone());
        let status = self.status(url).cloned().unwrap_or(FeedStatus {
            url: url.to_owned(),
            title: subscription_title.unwrap_or_else(|| url.to_owned()),
            link: None,
            checked: None,
            error: None,
            updating: false,
            unread: 0,
        });
        let active = self.view() == View::Feed(url.to_owned());
        let icon = self.feed_icon(url, &status.title, status.link.as_deref(), cx);
        let trailing: Option<AnyElement> = if status.updating {
            Some(::ui::Icon::new("loader-circle").size(::ui::IconSize::Sm).color(pal.muted_foreground).into_any_element())
        } else if let Some(error) = &status.error {
            Some(
                div()
                    .id(SharedString::from(format!("feed-error-{url}")))
                    .tooltip(::ui::tip(error.clone()))
                    .child(::ui::Icon::new("circle-alert").size(::ui::IconSize::Sm).color(pal.warning))
                    .into_any_element(),
            )
        } else {
            self.count(status.unread, active, pal)
        };
        let choose = url.to_owned();
        let menu_url = url.to_owned();
        let open = self.menu.as_ref().is_some_and(|m| m.url == url);
        let tooltip = match &status.error {
            Some(error) => format!("{}: {error}", status.title),
            None => status.title.clone(),
        };
        self.nav_row(SharedString::from(format!("feed-{url}")), active, nested, pal)
            .child(
                div()
                    .id(SharedString::from(format!("feed-item-{url}")))
                    .flex_1()
                    .min_w_0()
                    .tooltip(::ui::tip(tooltip))
                    .child(self.nav_item(Some(icon), status.title.clone(), trailing))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(View::Feed(choose.clone()), cx))),
            )
            .child(
                div()
                    .id(SharedString::from(format!("feed-menu-{url}")))
                    .flex_none()
                    .size(px(24.))
                    .mr(px(2.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(!open, |d| d.invisible().group_hover("feeds-nav-row", |s| s.visible()))
                    .hover(move |s| s.bg(pal.hover))
                    .when(!open, |d| d.tooltip(::ui::tip("More actions")))
                    .child(::ui::Icon::new("ellipsis").size(::ui::IconSize::Sm).color(pal.muted_foreground))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if ::ui::press::reopens_click(&format!("feeds-menu:{menu_url}"), event) {
                            return;
                        }
                        this.menu = Some(Menu { url: menu_url.clone(), confirming: false, at: event.position() });
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_nav(&mut self, narrow: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let view = self.view();
        let parsed = self.feeds.read(cx).parsed.clone();
        let (exists, path) = {
            let feeds = self.feeds.read(cx);
            (feeds.exists, feeds.path.clone())
        };
        let statuses: Vec<FeedStatus> = self.result.as_ref().map(|r| r.feeds.clone()).unwrap_or_default();
        let unread: usize = statuses.iter().map(|f| f.unread).sum();
        let updating = statuses.iter().any(|f| f.updating);
        let any = !parsed.subscriptions.is_empty();
        let top = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(8.))
            .pr(px(2.))
            .pb(px(8.))
            .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Feeds"))
            .child(
                ::ui::Button::new("feeds-refresh-all")
                    .icon("refresh-cw")
                    .quiet()
                    .tooltip("Refresh all (r)")
                    .disabled(!any || updating)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(None, cx))),
            )
            .child(
                ::ui::Button::new("feeds-add")
                    .icon("plus")
                    .quiet()
                    .tooltip("Discover and add feeds")
                    .on_click(cx.listener(|this, _, _, cx| this.choose(View::Discover, cx))),
            )
            .when(narrow, |d| {
                d.child(::ui::Button::new("feeds-hide-overlay").icon("panel-left").quiet().on_click(cx.listener(|this, _, _, cx| {
                    this.overlay = false;
                    cx.notify();
                })))
            });
        let simple = |this: &Self,
                      id: &'static str,
                      icon: &str,
                      title: &'static str,
                      active: bool,
                      trailing: Option<AnyElement>,
                      target: View,
                      cx: &mut Context<Self>| {
            let icon = div().child(::ui::Icon::new(icon).color(if active { pal.selected_foreground } else { pal.muted_foreground }));
            this.nav_row(id.into(), active, false, pal)
                .child(this.nav_item(Some(icon), title, trailing))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(target.clone(), cx)))
                .into_any_element()
        };
        let mut nav = div()
            .id("feeds-nav")
            .flex()
            .flex_col()
            .gap(px(1.))
            .pt(px(10.))
            .px(px(8.))
            .pb(px(16.))
            .bg(pal.surface_sunken)
            .border_r_1()
            .border_color(pal.border)
            .overflow_y_scroll()
            .h_full()
            .child(top);
        let unread_count = self.count(unread, view == View::All, pal);
        nav = nav.child(simple(self, "feeds-nav-discover", "compass", "Discover", view == View::Discover, None, View::Discover, cx));
        nav = nav.child(simple(self, "feeds-nav-all", "inbox", "All articles", view == View::All, unread_count, View::All, cx));
        nav = nav.child(simple(self, "feeds-nav-starred", "star", "Starred", view == View::Starred, None, View::Starred, cx));
        if any {
            nav = nav.child(
                div()
                    .mt(px(12.))
                    .mx(px(8.))
                    .mb(px(4.))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.muted_foreground)
                    .child("Subscriptions"),
            );
        }
        for subscription in parsed.subscriptions.iter().filter(|s| s.folder.is_empty()) {
            let row = self.render_feed_row(&subscription.url, false, pal, cx);
            nav = nav.child(row);
        }
        for name in &parsed.folders {
            let urls = self.folder_feeds(name, cx);
            let open = !self.collapsed.contains(name);
            let count: usize = urls.iter().map(|u| statuses.iter().find(|s| s.url == *u).map_or(0, |s| s.unread)).sum();
            let active = view == View::Folder(name.clone());
            let (toggle_name, choose_name) = (name.clone(), name.clone());
            let row = self
                .nav_row(SharedString::from(format!("folder-{name}")), active, false, pal)
                .child(
                    div()
                        .id(SharedString::from(format!("folder-toggle-{name}")))
                        .flex_none()
                        .w(px(20.))
                        .h(px(24.))
                        .ml(px(2.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(
                            ::ui::Icon::new(if open { "chevron-down" } else { "chevron-right" })
                                .size(::ui::IconSize::Sm)
                                .color(pal.muted_foreground),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.collapsed.remove(&toggle_name) {
                                this.collapsed.insert(toggle_name.clone());
                            }
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("folder-item-{name}")))
                        .flex_1()
                        .min_w_0()
                        .child(
                            self.nav_item(
                                Some(div().child(::ui::Icon::new("folder-open").color(if active {
                                    pal.selected_foreground
                                } else {
                                    pal.muted_foreground
                                }))),
                                name.clone(),
                                self.count(count, active, pal),
                            )
                            .pl(px(2.)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(View::Folder(choose_name.clone()), cx))),
                );
            nav = nav.child(row);
            if open {
                for url in urls {
                    let feed_row = self.render_feed_row(&url, true, pal, cx);
                    nav = nav.child(feed_row);
                }
            }
        }
        let note_path = path.clone();
        nav = nav.child(div().flex_1().min_h(px(12.))).child(
            div()
                .id("feeds-subscriptions-note")
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(pal.muted_foreground)
                .tooltip(::ui::tip(path))
                .child(::ui::Icon::new("file-text").size(::ui::IconSize::Sm).color(pal.muted_foreground))
                .child("Subscriptions note")
                .map(|d| {
                    if exists {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(pal.hover).text_color(pal.hover_foreground))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(FeedsEvent::OpenNote(note_path.clone()))))
                    } else {
                        d.opacity(0.5)
                    }
                }),
        );
        nav.into_any_element()
    }

    fn render_row(&mut self, index: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = *::ui::colors(cx);
        let Some(item) = self.result.as_ref().and_then(|r| r.items.get(index)).cloned() else { return div().into_any_element() };
        let selected = self.selected().as_deref() == Some(item.key.as_str());
        let feed_title = self.status(&item.feed).map(|f| f.title.clone()).unwrap_or_else(|| host(item.link.as_deref()));
        let now = ::feeds::service::now_ms();
        let thumbnail = item.image.as_ref().and_then(|url| self.images.update(cx, |images, cx| images.image(url, 128, cx)));
        let highlighted = selected;
        let muted = pal.muted_foreground;
        let meta = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .text_size(px(11.5))
            .text_color(muted)
            .when(!item.read, |d| d.child(div().flex_none().size(px(7.)).rounded_full().bg(pal.accent)))
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(feed_title))
            .when(item.starred, |d| d.child(::ui::Icon::filled("star").size_px(px(12.)).color(pal.warning)))
            .when(item.audio, |d| d.child(::ui::Icon::new("headphones").size(::ui::IconSize::Xs).color(muted)))
            .child(div().ml_auto().flex_none().font_features(::ui::tabular()).child(ago(item.time(), now)));
        let text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(if item.read { FontWeight::MEDIUM } else { FontWeight::SEMIBOLD })
                    .line_height(relative(1.35))
                    .line_clamp(2)
                    .text_ellipsis()
                    .when(item.read && !highlighted, |d| d.text_color(muted))
                    .child(item.title.clone()),
            )
            .when(!item.summary.is_empty() && item.summary != item.title, |d| {
                d.child(
                    div()
                        .text_size(px(12.5))
                        .line_height(relative(1.4))
                        .text_color(muted)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(item.summary.clone()),
                )
            });
        let body = div().flex().gap(px(10.)).min_w_0().child(text).children(thumbnail.map(|image| {
            div()
                .flex_none()
                .w(px(64.))
                .h(px(48.))
                .rounded(px(6.))
                .overflow_hidden()
                .bg(pal.hover)
                .child(img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Cover))
        }));
        let selected_bg = ::ui::colors(cx).accent_soft;
        let row_item = item.clone();
        div()
            .px(px(6.))
            .pt(px(if index == 0 { 4. } else { 1. }))
            .child(
                div()
                    .id(SharedString::from(format!("article-{}", item.key)))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .map(|d| {
                        if selected {
                            d.bg(selected_bg)
                        } else {
                            d.hover(move |s| s.bg(pal.list_hover).text_color(pal.list_hover_foreground))
                        }
                    })
                    .child(meta)
                    .child(body)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open(&row_item, cx);
                        window.focus(&this.focus_handle, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_list(&mut self, nav: bool, narrow: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let view = self.view();
        let filter = self.filter();
        let title = match &view {
            View::All | View::Discover => "All articles".to_owned(),
            View::Starred => "Starred".into(),
            View::Folder(name) => name.clone(),
            View::Feed(url) => self.status(url).map(|f| f.title.clone()).unwrap_or_else(|| "Feed".into()),
        };
        let updating = self.result.as_ref().is_some_and(|r| r.feeds.iter().any(|f| f.updating));
        let mut header =
            div().flex().items_center().gap(px(6.)).pl(px(14.)).pr(px(10.)).pt(px(10.)).pb(px(8.)).border_b_1().border_color(pal.border);
        if !nav || narrow {
            header = header.child(::ui::Button::new("feeds-show-nav").icon("panel-left").quiet().tooltip("Show sidebar").on_click(
                cx.listener(move |this, _, _, cx| {
                    if narrow {
                        this.overlay = true;
                        cx.notify();
                    } else {
                        let mut patch = Map::new();
                        patch.insert("nav".into(), true.into());
                        this.patch(patch, cx);
                    }
                }),
            ));
        }
        header = header.child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.clone()),
        );
        if !narrow && nav {
            header = header.child(::ui::Button::new("feeds-hide-nav").icon("panel-left").quiet().tooltip("Hide sidebar").on_click(
                cx.listener(|this, _, _, cx| {
                    let mut patch = Map::new();
                    patch.insert("nav".into(), false.into());
                    this.patch(patch, cx);
                }),
            ));
        }
        if view != View::Starred {
            let segment = |id: &'static str, label: &'static str, value: &'static str, checked: bool, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .px(px(9.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .map(|d| {
                        if checked {
                            d.bg(pal.surface).text_color(pal.foreground).font_weight(FontWeight::SEMIBOLD).shadow_sm()
                        } else {
                            d.text_color(pal.muted_foreground)
                        }
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut patch = Map::new();
                        patch.insert("filter".into(), value.into());
                        patch.insert("article".into(), Value::Null);
                        this.patch(patch, cx);
                    }))
            };
            header = header.child(
                div()
                    .flex()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(7.))
                    .bg(pal.hover.opacity(0.6))
                    .child(segment("feeds-filter-unread", "Unread", "unread", filter == Filter::Unread, cx))
                    .child(segment("feeds-filter-all", "All", "all", filter == Filter::All, cx)),
            );
        }
        header = header.child(::ui::Button::new("feeds-mark-all").icon("check-check").quiet().tooltip("Mark all as read (⇧A)").on_click(
            cx.listener(|this, _, _, cx| {
                let feeds = this.view_feeds(cx);
                this.mark_all(feeds, true, cx);
            }),
        ));
        let error = match &view {
            View::Feed(url) => self.status(url).and_then(|f| f.error.clone()),
            _ => None,
        };
        let count = self.result.as_ref().map_or(0, |r| r.items.len());
        let total = self.result.as_ref().map_or(0, |r| r.total);
        let empty_text = if self.result.is_none() {
            Some("Loading…")
        } else if count == 0 {
            Some(if filter == Filter::Unread {
                "You’re all caught up."
            } else if view == View::Starred {
                "Star articles to keep them here."
            } else if updating {
                "Fetching articles…"
            } else {
                "No articles yet."
            })
        } else {
            None
        };
        let more = (count > 0 && total > count && filter != Filter::Unread).then(|| format!("Showing the newest {count} of {total}."));
        let list: AnyElement = if count > 0 {
            list(self.list.clone(), cx.processor(|this, index, window, cx| this.render_row(index, window, cx)))
                .size_full()
                .into_any_element()
        } else {
            div().into_any_element()
        };
        div()
            .id("feeds-list")
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(header)
            .children(error.map(|e| div().mx(px(12.)).mt(px(8.)).child(error_line(&e, pal))))
            .child(div().flex_1().min_h_0().pb(px(16.)).child(list))
            .children(empty_text.map(|t| {
                div()
                    .absolute()
                    .top(px(60.))
                    .left_0()
                    .right_0()
                    .px(px(16.))
                    .py(px(28.))
                    .text_center()
                    .text_color(pal.muted_foreground)
                    .child(t)
            }))
            .children(more.map(|t| div().px(px(16.)).py(px(8.)).text_center().text_size(px(12.)).text_color(pal.muted_foreground).child(t)))
            .into_any_element()
    }

    fn render_reader(&mut self, single: bool, pal: ::ui::Colors, cx: &mut Context<Self>) -> AnyElement {
        let Some(shown) = self.shown() else {
            let has_items = self.result.as_ref().is_some_and(|r| !r.items.is_empty());
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_color(pal.muted_foreground)
                .child(div().opacity(0.5).child(::ui::Icon::new("rss").size_px(px(28.)).color(pal.muted_foreground)))
                .child(if has_items { "Choose an article to read." } else { "" })
                .child(div().text_size(px(12.)).child("j / k to move · s to star · o to open the original"))
                .into_any_element();
        };
        self.sync_reader(cx);
        let vault = self.feeds.read(cx).vault.clone();
        let saved = shown.item.saved.clone().filter(|path| vault.join(path).is_file());
        let starred = shown.item.starred;
        let read = shown.item.read;
        let key = shown.item.key.clone();
        let (star_key, read_key) = (key.clone(), key.clone());
        let mut bar = div().flex().items_center().gap(px(4.)).px(px(12.)).py(px(8.)).border_b_1().border_color(pal.border);
        if single {
            bar = bar.child(::ui::Button::new("feeds-back").icon("arrow-left").quiet().tooltip("Back").on_click(cx.listener(
                |this, _, _, cx| {
                    let mut patch = Map::new();
                    patch.insert("article".into(), Value::Null);
                    this.patch(patch, cx);
                },
            )));
        }
        bar = bar.child(div().flex_1());
        let star = if starred { ::ui::Icon::from_path(icons::filled_path("star")).color(pal.warning) } else { ::ui::Icon::new("star") };
        bar = bar.child(
            ::ui::Button::new("feeds-star").leading(star).quiet().tooltip(if starred { "Unstar (s)" } else { "Star (s)" }).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.mark(vec![star_key.clone()], Mark { starred: Some(!starred), ..Default::default() }, cx)
                }),
            ),
        );
        bar = bar.child(
            ::ui::Button::new("feeds-read")
                .icon(if read { "inbox" } else { "check" })
                .quiet()
                .tooltip(if read { "Mark as unread (m)" } else { "Mark as read (m)" })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.mark(vec![read_key.clone()], Mark { read: Some(!read), ..Default::default() }, cx)
                })),
        );
        let save = match saved {
            Some(path) => ::ui::Button::new("feeds-open-note")
                .label("Open note")
                .icon("file-text")
                .secondary()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(FeedsEvent::OpenNote(path.clone())))),
            None => ::ui::Button::new("feeds-save")
                .label("Save as note")
                .icon("file-plus-corner")
                .secondary()
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        };
        bar = bar.child(save);
        if let Some(link) = shown.item.link.clone() {
            bar = bar.child(
                ::ui::Button::new("feeds-original")
                    .icon("external-link")
                    .quiet()
                    .tooltip("Open original (o)")
                    .on_click(cx.listener(move |this, _, _, cx| this.open_external(&link, cx))),
            );
        }
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.editor.clone()))
            .into_any_element()
    }

    fn render_menu(&mut self, _: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let url = menu.url.clone();
        let status = self.status(&url).cloned();
        let link = status.as_ref().and_then(|s| s.link.clone());
        let confirming = menu.confirming;
        let (refresh, mark, unsubscribe) = (url.clone(), url.clone(), url.clone());
        let mut content = ::ui::Panel::popover().p(px(4.)).w(px(220.)).flex().flex_col();
        content = content.child(::ui::MenuRow::new("feeds-menu-refresh", "Refresh").icon("refresh-cw").on_click(cx.listener(
            move |this, _, _, cx| {
                this.menu = None;
                this.refresh(Some(vec![refresh.clone()]), cx);
            },
        )));
        content = content.child(::ui::MenuRow::new("feeds-menu-mark", "Mark all as read").icon("check-check").on_click(cx.listener(
            move |this, _, _, cx| {
                this.menu = None;
                this.mark_all(Some(vec![mark.clone()]), false, cx);
            },
        )));
        if let Some(link) = link {
            content = content.child(::ui::MenuRow::new("feeds-menu-site", "Open website").icon("external-link").on_click(cx.listener(
                move |this, _, _, cx| {
                    this.menu = None;
                    this.open_external(&link, cx);
                },
            )));
        }
        content = content.child(
            ::ui::MenuRow::new("feeds-menu-unsubscribe", if confirming { "Unsubscribe from this feed" } else { "Unsubscribe" })
                .icon("rss")
                .danger()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(menu) = &mut this.menu else { return };
                    if !menu.confirming {
                        menu.confirming = true;
                        cx.notify();
                        return;
                    }
                    this.menu = None;
                    this.unsubscribe(&unsubscribe, cx);
                })),
        );
        let close = cx.entity().downgrade();
        Some(
            ::ui::popover_at(format!("feeds-menu:{}", menu.url), menu.at, content, move |_, cx| {
                let _ = close.update(cx, |this, cx| {
                    this.menu = None;
                    cx.notify();
                });
            })
            .into_any_element(),
        )
    }

    fn render_notice(&mut self, _: ::ui::Colors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.notice.as_ref()?;
        let label = match &notice.action {
            Some(NoticeAction::Undo(_)) => Some("Undo"),
            Some(NoticeAction::Open(_)) => Some("Open"),
            None => None,
        };
        Some(
            div()
                .absolute()
                .bottom(px(16.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(div().id("feeds-notice").occlude().max_w(relative(0.9)).child(::ui::Toast::new(notice.text.clone()).when_some(
                    label,
                    |toast, label| {
                        toast.action(
                            ::ui::Button::new("feeds-notice-action")
                                .label(label)
                                .link()
                                .on_click(cx.listener(|this, _, _, cx| this.run_notice(cx))),
                        )
                    },
                )))
                .into_any_element(),
        )
    }
}

impl Focusable for FeedsPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FeedsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let pal = *::ui::colors(cx);
        let width = self.width.get();
        let (narrow, single) = (width < 700., width < 1000.);
        if self.laid_out != (narrow, single) {
            self.laid_out = (narrow, single);
        }
        let empty = self.empty(cx);
        // Discover opens when there is nothing to read yet.
        if empty && !self.was_empty && self.view() != View::Discover {
            cx.on_next_frame(window, |this, _, cx| {
                let mut patch = Map::new();
                patch.insert("view".into(), "discover".into());
                this.patch(patch, cx);
            });
        }
        self.was_empty = empty;
        let nav = if narrow { self.overlay } else { self.state.get("nav") != Some(&Value::Bool(false)) };
        let view = self.view();
        let reader_open = self.shown().is_some();
        let measure = {
            let cell = self.width.clone();
            let entity = cx.entity().downgrade();
            canvas(
                move |bounds, _, cx| {
                    let width = f32::from(bounds.size.width);
                    let old = cell.get();
                    cell.set(width);
                    // Crossing a width the layout changes at draws again.
                    if (old < 700.) != (width < 700.) || (old < 1000.) != (width < 1000.) {
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let mut root = div()
            .id("feeds-pane")
            .track_focus(&self.focus_handle)
            .key_context("FeedsPane")
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .bg(pal.document)
            .text_color(pal.foreground)
            .font_family(::ui::FONT)
            .text_size(px(13.))
            .child(measure);
        if nav && !narrow {
            let sidebar = self.render_nav(false, pal, cx);
            root = root.child(div().w(px(240.)).flex_none().h_full().child(sidebar));
        }
        if empty || view == View::Discover {
            root = root.child(div().flex_1().min_w_0().h_full().child(self.discover.clone()));
        } else {
            let show_list = !single || !reader_open;
            let show_reader = !single || reader_open;
            if show_list {
                let list = self.render_list(nav, narrow, pal, cx);
                let list_box = div().h_full().relative().min_w_0().border_r_1().border_color(pal.border).child(list);
                root = root.child(if single { list_box.flex_1().border_r_0() } else { list_box.w(px(380.)).min_w(px(280.)) });
            }
            if show_reader {
                let reader = self.render_reader(single, pal, cx);
                root = root.child(div().flex_1().min_w_0().h_full().child(reader));
            }
        }
        if nav && narrow {
            let sidebar = self.render_nav(true, pal, cx);
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px((width * 0.85).min(280.)))
                    .shadow(vec![BoxShadow {
                        color: hsla(0., 0., 0., 0.4),
                        offset: point(px(0.), px(8.)),
                        blur_radius: px(28.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .child(sidebar),
            );
        }
        if let Some(menu) = self.render_menu(pal, cx) {
            root = root.child(menu);
        }
        if let Some(notice) = self.render_notice(pal, cx) {
            root = root.child(notice);
        }
        root
    }
}
