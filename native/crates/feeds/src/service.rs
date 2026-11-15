//! Fetched feeds and what was read or starred, for one vault, in app data
//! (`FeedService` in `electron/feeds.ts`). Like the search index this is a
//! cache of other people's content, rebuilt by fetching again; read and
//! starred marks are operational state, like notification state. What you
//! keep goes into the vault as notes.
//!
//! - **On disk:** one JSON file per feed (`feed-<hash>.json`: its address,
//!   title, link, kind, `ETag`/`Last-Modified`, when it was checked, its
//!   error and items) and `marks.json` (read, starred, saved), the shapes
//!   Electron writes, in the native app's support folder
//!   (`feeds/<vault hash>/`). Written through a temporary file.
//! - **Fetching:** four feeds at a time, conditionally, each answer merged
//!   by item id; each feed keeps its newest 200 items (1,000 for a followed
//!   page) plus starred ones. A feed already being fetched is waited for,
//!   not fetched twice. Feeds refresh when their last check is over 30
//!   minutes old ([`FeedService::refresh_stale`], which the app calls when
//!   the vault opens and every 5 minutes).
//! - **Threads:** every method blocks; the app calls them off the UI thread.
//!   `emit` is called after each change, from whichever thread made it.

use crate::js;
use crate::net::{Net, NetError, Response};
use crate::parse::{self, FeedFormatError, FeedItem, Media, ParsedFeed};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// `refreshAfter`.
pub const REFRESH_AFTER_MS: i64 = 30 * 60_000;
/// How often the app looks for stale feeds.
pub const CHECK_EVERY_MS: u64 = 5 * 60_000;
/// `keepPerFeed`, `keepPerPage`.
pub const KEEP_PER_FEED: usize = 200;
pub const KEEP_PER_PAGE: usize = 1000;
/// `parallel`.
pub const PARALLEL: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Feed,
    Page,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredItem {
    #[serde(flatten)]
    pub item: FeedItem,
    pub key: String,
    pub added: i64,
}

impl StoredItem {
    fn time(&self) -> i64 {
        self.item.published.unwrap_or(self.added)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFeed {
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub items: Vec<StoredItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    #[serde(default)]
    pub read: BTreeMap<String, i64>,
    #[serde(default)]
    pub starred: BTreeMap<String, i64>,
    #[serde(default)]
    pub saved: BTreeMap<String, String>,
}

/// `FeedStatus`: a subscription as the sidebar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedStatus {
    pub url: String,
    pub title: String,
    pub link: Option<String>,
    pub checked: Option<i64>,
    pub error: Option<String>,
    pub updating: bool,
    pub unread: usize,
}

/// `FeedListItem`.
#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub key: String,
    pub feed: String,
    pub title: String,
    pub link: Option<String>,
    pub author: Option<String>,
    pub published: Option<i64>,
    pub added: i64,
    pub summary: String,
    pub image: Option<String>,
    pub audio: bool,
    pub read: bool,
    pub starred: bool,
    pub saved: Option<String>,
}

impl ListItem {
    pub fn time(&self) -> i64 {
        self.published.unwrap_or(self.added)
    }
}

/// `FeedArticle`.
#[derive(Clone, Debug, PartialEq)]
pub struct Article {
    pub item: ListItem,
    pub content: Option<String>,
    pub media: Option<Media>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Unread,
    Starred,
}

/// `FeedQuery`.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub feeds: Option<Vec<String>>,
    pub filter: Filter,
    pub limit: Option<usize>,
}

/// `FeedListResult`.
#[derive(Clone, Debug, PartialEq)]
pub struct ListResult {
    pub items: Vec<ListItem>,
    pub total: usize,
    pub feeds: Vec<FeedStatus>,
}

/// `FeedMark`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub read: Option<bool>,
    pub starred: Option<bool>,
    /// `Some(None)` forgets the saved note.
    pub saved: Option<Option<String>>,
}

/// `FeedCandidate`.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub url: String,
    pub title: String,
    /// A site without a feed, followed by watching the page for new links.
    pub page: bool,
    /// The newest item's date.
    pub updated: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Directory,
    Feedly,
    Podcasts,
    Site,
}

/// `FeedResult`: a search or directory result.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub site: Option<String>,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub subscribers: Option<f64>,
    pub episodes: Option<f64>,
    pub updated: Option<i64>,
    pub dormant: bool,
    pub podcast: bool,
    pub page: bool,
    pub source: Source,
}

impl SearchResult {
    pub fn new(url: &str, title: &str, source: Source) -> SearchResult {
        SearchResult {
            url: url.into(),
            title: title.into(),
            site: None,
            description: None,
            icon: None,
            subscribers: None,
            episodes: None,
            updated: None,
            dormant: false,
            podcast: false,
            page: false,
            source,
        }
    }
}

/// `FeedPreview`.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub url: String,
    pub title: String,
    pub link: Option<String>,
    pub page: bool,
    pub updated: Option<i64>,
    pub items: Vec<PreviewItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewItem {
    pub title: String,
    pub link: Option<String>,
    pub published: Option<i64>,
}

/// The directories words are searched in (tests point them at a local server).
#[derive(Clone, Debug)]
pub struct SearchEndpoints {
    pub feeds: String,
    pub podcasts: String,
}

impl Default for SearchEndpoints {
    fn default() -> Self {
        SearchEndpoints { feeds: "https://cloud.feedly.com/v3/search/feeds".into(), podcasts: "https://itunes.apple.com/search".into() }
    }
}

pub struct Options {
    /// This vault's folder (`<support>/feeds/<hash of the vault>`).
    pub directory: PathBuf,
    pub net: Arc<dyn Net>,
    pub emit: Arc<dyn Fn() + Send + Sync>,
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub search: SearchEndpoints,
}

/// The folder a vault's feeds are kept in, under `support`.
pub fn vault_directory(support: &Path, root: &str) -> PathBuf {
    support.join("feeds").join(js::hash(root, 16))
}

/// The wall clock, in milliseconds since the epoch.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Default)]
struct State {
    subscriptions: Vec<(String, String)>,
    /// Each feed without its items' content.
    feeds: HashMap<String, StoredFeed>,
    marks: Marks,
    updating: HashSet<String>,
    /// Full feed files, most recent last, for article content.
    cache: Vec<(String, Arc<StoredFeed>)>,
}

pub struct FeedService {
    options: Options,
    state: Mutex<State>,
    done: Condvar,
}

fn write_json(file: &Path, value: &impl Serialize) -> Result<(), String> {
    let dir = file.parent().ok_or("No folder.")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temporary = file.with_extension(format!("{}.{}.tmp", std::process::id(), now_ms()));
    std::fs::write(&temporary, serde_json::to_vec(value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&temporary, file).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        e.to_string()
    })
}

fn without_content(feed: &StoredFeed) -> StoredFeed {
    let mut copy = feed.clone();
    for item in &mut copy.items {
        item.item.content = None;
    }
    copy
}

/// `read`: a fetched document as feed items: a feed, or a page's links when
/// following a site without one.
fn read(body: &str, url: &str, kind: Option<Kind>) -> Result<(ParsedFeed, Kind), FeedFormatError> {
    if kind != Some(Kind::Page) {
        match parse::parse_feed(body, url) {
            Ok(feed) => return Ok((feed, Kind::Feed)),
            Err(error) => {
                let html = regex::Regex::new(r"(?i)<(html|body|a)\b").unwrap();
                if kind == Some(Kind::Feed) || !html.is_match(body) {
                    return Err(error);
                }
            }
        }
    }
    let links = parse::page_links(body, url);
    if links.is_empty() {
        return Err(FeedFormatError(
            if kind == Some(Kind::Page) { "This page no longer lists any links to follow." } else { "This address is not a feed." }.into(),
        ));
    }
    let title = parse::page_title(body);
    Ok((
        ParsedFeed {
            title: if title.is_empty() { parse::hostname(url) } else { title },
            link: Some(url.to_owned()),
            description: None,
            items: links
                .into_iter()
                .map(|link| FeedItem {
                    id: link.link.clone(),
                    title: link.title,
                    link: Some(link.link),
                    summary: String::new(),
                    ..Default::default()
                })
                .collect(),
        },
        Kind::Page,
    ))
}

fn final_url(response: &Response, asked: &str) -> String {
    if response.url.is_empty() { asked.to_owned() } else { response.url.clone() }
}

impl FeedService {
    /// Opens a vault's feeds: reads the cache and marks (blocking).
    pub fn open(options: Options) -> Arc<FeedService> {
        let mut state = State::default();
        let directory = &options.directory;
        if let Ok(text) = std::fs::read_to_string(directory.join("marks.json"))
            && let Ok(marks) = serde_json::from_str::<Marks>(&text)
        {
            state.marks = marks;
        }
        if let Ok(entries) = std::fs::read_dir(directory) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("feed-") || !name.ends_with(".json") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
                let Ok(stored) = serde_json::from_str::<StoredFeed>(&text) else { continue };
                if stored.url.is_empty() {
                    continue;
                }
                state.feeds.insert(stored.url.clone(), without_content(&stored));
            }
        }
        // Until 0.2.210, following a page marked every link it then listed
        // as read, at the moment of that first fetch, which is also when its
        // first link was added. Those marks are cleared so the links are
        // unread, as a new feed's are; marks from reading carry other times.
        let mut cleared = false;
        for feed in state.feeds.values().filter(|f| f.kind == Some(Kind::Page)) {
            let added: HashSet<i64> = feed.items.iter().map(|i| i.added).collect();
            for item in &feed.items {
                if let Some(at) = state.marks.read.get(&item.key).copied()
                    && added.contains(&at)
                    && at >= item.added
                    && at - item.added < KEEP_PER_PAGE as i64
                {
                    state.marks.read.remove(&item.key);
                    cleared = true;
                }
            }
        }
        let service = Arc::new(FeedService { options, state: Mutex::new(state), done: Condvar::new() });
        if cleared {
            service.save_marks();
        }
        service
    }

    fn now(&self) -> i64 {
        (self.options.now)()
    }

    fn emit(&self) {
        (self.options.emit)();
    }

    fn feed_file(&self, url: &str) -> PathBuf {
        self.options.directory.join(format!("feed-{}.json", js::hash(url, 16)))
    }

    fn save_marks(&self) {
        let marks = self.state.lock().unwrap().marks.clone();
        if let Err(error) = write_json(&self.options.directory.join("marks.json"), &marks) {
            log::warn!("feeds: marks not saved: {error}");
        }
    }

    /// `sync`: the vault's subscriptions (http and https only), from its
    /// note. Returns the feeds that are due a refresh.
    pub fn sync(&self, subscriptions: &[(String, String)]) -> Vec<String> {
        let mut state = self.state.lock().unwrap();
        state.subscriptions = subscriptions
            .iter()
            .filter(|(url, _)| url.to_ascii_lowercase().starts_with("http://") || url.to_ascii_lowercase().starts_with("https://"))
            .cloned()
            .collect();
        drop(state);
        self.stale()
    }

    /// The subscriptions last checked over 30 minutes ago.
    pub fn stale(&self) -> Vec<String> {
        let now = self.now();
        let state = self.state.lock().unwrap();
        state
            .subscriptions
            .iter()
            .filter(|(url, _)| state.feeds.get(url).and_then(|f| f.checked).unwrap_or(0) < now - REFRESH_AFTER_MS)
            .map(|(url, _)| url.clone())
            .collect()
    }

    /// `refreshStale`.
    pub fn refresh_stale(&self) {
        let stale = self.stale();
        if !stale.is_empty() {
            self.refresh(Some(&stale));
        }
    }

    /// `refresh`: fetches now, the given feeds or every subscription, four
    /// at a time; returns once they're all done.
    pub fn refresh(&self, urls: Option<&[String]>) {
        let wanted: Vec<String> = {
            let state = self.state.lock().unwrap();
            let all: Vec<String> =
                urls.map(<[String]>::to_vec).unwrap_or_else(|| state.subscriptions.iter().map(|(u, _)| u.clone()).collect());
            let mut seen = HashSet::new();
            all.into_iter().filter(|u| seen.insert(u.clone())).collect()
        };
        let (running, queue): (Vec<String>, Vec<String>) = {
            let mut state = self.state.lock().unwrap();
            let (running, queue): (Vec<String>, Vec<String>) = wanted.into_iter().partition(|u| state.updating.contains(u));
            for url in &queue {
                state.updating.insert(url.clone());
            }
            (running, queue)
        };
        if !queue.is_empty() {
            self.emit();
            let queue = Mutex::new(queue.into_iter().collect::<std::collections::VecDeque<_>>());
            let workers = PARALLEL.min(queue.lock().unwrap().len());
            std::thread::scope(|scope| {
                for _ in 0..workers {
                    scope.spawn(|| {
                        loop {
                            let Some(url) = queue.lock().unwrap().pop_front() else { break };
                            self.update(&url);
                            self.state.lock().unwrap().updating.remove(&url);
                            self.done.notify_all();
                            self.emit();
                        }
                    });
                }
            });
        }
        let mut state = self.state.lock().unwrap();
        while running.iter().any(|u| state.updating.contains(u)) {
            state = self.done.wait(state).unwrap();
        }
    }

    /// Whether any feed is being fetched.
    pub fn updating(&self) -> bool {
        !self.state.lock().unwrap().updating.is_empty()
    }

    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Response, NetError> {
        self.options.net.get(url, headers)
    }

    /// `update`: fetches one feed (conditionally) and merges its items.
    fn update(&self, url: &str) {
        let previous = self.read_feed(url);
        let now = self.now();
        let title = self
            .state
            .lock()
            .unwrap()
            .subscriptions
            .iter()
            .find(|(u, _)| u == url)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| url.to_owned());
        let mut next = previous.as_deref().cloned().unwrap_or(StoredFeed {
            url: url.into(),
            title,
            link: None,
            kind: None,
            etag: None,
            last_modified: None,
            checked: None,
            error: None,
            items: Vec::new(),
        });
        next.checked = Some(now);
        let mut headers: Vec<(&str, &str)> = Vec::new();
        let (etag, modified) = (previous.as_ref().and_then(|p| p.etag.clone()), previous.as_ref().and_then(|p| p.last_modified.clone()));
        if let Some(etag) = &etag {
            headers.push(("if-none-match", etag));
        }
        if let Some(modified) = &modified {
            headers.push(("if-modified-since", modified));
        }
        let result: Result<(), String> = (|| {
            let response = self.get(url, &headers).map_err(|e| e.to_string())?;
            if response.status == 304 {
                next.error = None;
                return Ok(());
            }
            if !response.ok() {
                let text = if response.status_text.is_empty() { String::new() } else { format!(" {}", response.status_text) };
                return Err(format!("The feed answered {}{text}.", response.status));
            }
            let address = final_url(&response, url);
            let (parsed, kind) = read(&response.text(), &address, previous.as_ref().and_then(|p| p.kind)).map_err(|e| e.0)?;
            next = self.merge(next.clone(), parsed, kind, now);
            next.kind = Some(kind);
            next.etag = response.header("etag").map(str::to_owned);
            next.last_modified = response.header("last-modified").map(str::to_owned);
            next.error = None;
            Ok(())
        })();
        if let Err(error) = result {
            log::info!("feeds: {url}: {error}");
            next.error = Some(error);
        }
        let file = self.feed_file(url);
        if let Err(error) = write_json(&file, &next) {
            log::warn!("feeds: {url} not cached: {error}");
        }
        let summary = without_content(&next);
        let mut state = self.state.lock().unwrap();
        let key = file.to_string_lossy().into_owned();
        state.cache.retain(|(k, _)| *k != key);
        state.cache.push((key, Arc::new(next)));
        while state.cache.len() > 4 {
            state.cache.remove(0);
        }
        state.feeds.insert(url.to_owned(), summary);
    }

    /// `merge`: a fetch's items into the stored feed, keyed by id; a
    /// followed page's links have no dates, so page order stands in. Like a
    /// feed's back catalogue, everything it lists when first followed
    /// starts unread.
    fn merge(&self, mut feed: StoredFeed, parsed: ParsedFeed, kind: Kind, now: i64) -> StoredFeed {
        let mut by_key: Vec<StoredItem> = std::mem::take(&mut feed.items);
        let mut index_of: HashMap<String, usize> = by_key.iter().enumerate().map(|(i, item)| (item.key.clone(), i)).collect();
        for (index, item) in parsed.items.into_iter().enumerate() {
            let key = js::hash(&format!("{}\n{}", feed.url, item.id), 20);
            let fallback = if kind == Kind::Page { now - index as i64 } else { now };
            match index_of.get(&key) {
                Some(&at) => {
                    let added = by_key[at].added;
                    by_key[at] = StoredItem { item, key, added };
                }
                None => {
                    index_of.insert(key.clone(), by_key.len());
                    by_key.push(StoredItem { item, key, added: fallback });
                }
            }
        }
        let keep = if kind == Kind::Page { KEEP_PER_PAGE } else { KEEP_PER_FEED };
        by_key.sort_by(|a, b| b.time().cmp(&a.time()));
        let starred = self.state.lock().unwrap().marks.starred.clone();
        feed.items = by_key
            .into_iter()
            .enumerate()
            .filter(|(index, item)| *index < keep || starred.contains_key(&item.key))
            .map(|(_, item)| item)
            .collect();
        if !parsed.title.is_empty() {
            feed.title = parsed.title;
        }
        if parsed.link.is_some() {
            feed.link = parsed.link;
        }
        feed
    }

    /// The full feed file (cached, the four most recent).
    fn read_feed(&self, url: &str) -> Option<Arc<StoredFeed>> {
        let file = self.feed_file(url);
        let key = file.to_string_lossy().into_owned();
        {
            let mut state = self.state.lock().unwrap();
            if let Some(at) = state.cache.iter().position(|(k, _)| *k == key) {
                let entry = state.cache.remove(at);
                let feed = entry.1.clone();
                state.cache.push(entry);
                return Some(feed);
            }
        }
        let stored: StoredFeed = serde_json::from_str(&std::fs::read_to_string(&file).ok()?).ok()?;
        let stored = Arc::new(stored);
        let mut state = self.state.lock().unwrap();
        state.cache.push((key, stored.clone()));
        while state.cache.len() > 4 {
            state.cache.remove(0);
        }
        Some(stored)
    }

    fn view(marks: &Marks, item: &StoredItem, feed: &str) -> ListItem {
        ListItem {
            key: item.key.clone(),
            feed: feed.to_owned(),
            title: item.item.title.clone(),
            link: item.item.link.clone(),
            author: item.item.author.clone().filter(|a| !a.is_empty()),
            published: item.item.published.filter(|p| *p != 0),
            added: item.added,
            summary: item.item.summary.clone(),
            image: item.item.image.clone(),
            audio: item.item.audio.is_some(),
            read: marks.read.contains_key(&item.key),
            starred: marks.starred.contains_key(&item.key),
            saved: marks.saved.get(&item.key).filter(|s| !s.is_empty()).cloned(),
        }
    }

    /// `list`: the subscriptions with their states, and the query's
    /// articles, newest first (at most `limit`, 400 by default).
    pub fn list(&self, query: &Query) -> ListResult {
        let state = self.state.lock().unwrap();
        let wanted: Vec<String> = query.feeds.clone().unwrap_or_else(|| state.subscriptions.iter().map(|(u, _)| u.clone()).collect());
        let feeds = state
            .subscriptions
            .iter()
            .map(|(url, title)| {
                let stored = state.feeds.get(url);
                FeedStatus {
                    url: url.clone(),
                    title: if !title.is_empty() {
                        title.clone()
                    } else {
                        stored.map(|s| s.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| url.clone())
                    },
                    link: stored.and_then(|s| s.link.clone()),
                    checked: stored.and_then(|s| s.checked).filter(|c| *c != 0),
                    error: stored.and_then(|s| s.error.clone()).filter(|e| !e.is_empty()),
                    updating: state.updating.contains(url),
                    unread: stored.map_or(0, |s| s.items.iter().filter(|i| !state.marks.read.contains_key(&i.key)).count()),
                }
            })
            .collect();
        let mut seen = HashSet::new();
        let mut matches = Vec::new();
        for url in wanted.iter().filter(|u| seen.insert((*u).clone())) {
            for item in state.feeds.get(url).map_or(&[][..], |f| &f.items[..]) {
                let read = state.marks.read.contains_key(&item.key);
                let starred = state.marks.starred.contains_key(&item.key);
                if query.filter == Filter::Unread && read || query.filter == Filter::Starred && !starred {
                    continue;
                }
                matches.push(Self::view(&state.marks, item, url));
            }
        }
        matches.sort_by(|a, b| b.time().cmp(&a.time()).then_with(|| a.key.cmp(&b.key)));
        let total = matches.len();
        matches.truncate(query.limit.unwrap_or(400));
        ListResult { items: matches, total, feeds }
    }

    /// `article`: one article with its content.
    pub fn article(&self, key: &str) -> Result<Article, String> {
        let found = {
            let state = self.state.lock().unwrap();
            state.feeds.iter().find(|(_, feed)| feed.items.iter().any(|i| i.key == key)).map(|(url, _)| url.clone())
        };
        let gone = || "This article is no longer available.".to_owned();
        let url = found.ok_or_else(gone)?;
        let feed = self.read_feed(&url).ok_or_else(gone)?;
        let stored = feed.items.iter().find(|i| i.key == key).ok_or_else(gone)?;
        let marks = self.state.lock().unwrap().marks.clone();
        Ok(Article {
            item: Self::view(&marks, stored, &url),
            content: stored.item.content.clone().filter(|c| !c.is_empty()),
            media: stored.item.audio.clone(),
        })
    }

    /// `mark`: read, starred and saved marks for `keys`.
    pub fn mark(&self, keys: &[String], change: &Mark) {
        let now = self.now();
        {
            let mut state = self.state.lock().unwrap();
            for key in keys {
                match change.read {
                    Some(true) => {
                        state.marks.read.entry(key.clone()).or_insert(now);
                    }
                    Some(false) => {
                        state.marks.read.remove(key);
                    }
                    None => {}
                }
                match change.starred {
                    Some(true) => {
                        state.marks.starred.entry(key.clone()).or_insert(now);
                    }
                    Some(false) => {
                        state.marks.starred.remove(key);
                    }
                    None => {}
                }
                match &change.saved {
                    Some(Some(path)) => {
                        state.marks.saved.insert(key.clone(), path.clone());
                    }
                    Some(None) => {
                        state.marks.saved.remove(key);
                    }
                    None => {}
                }
            }
        }
        self.save_marks();
        self.emit();
    }

    /// `markAll`: everything published by `before` read, in the given feeds
    /// or all; returns what changed, for Undo.
    pub fn mark_all(&self, feeds: Option<&[String]>, before: i64) -> Vec<String> {
        let keys: Vec<String> = {
            let state = self.state.lock().unwrap();
            let urls: Vec<String> =
                feeds.map(<[String]>::to_vec).unwrap_or_else(|| state.subscriptions.iter().map(|(u, _)| u.clone()).collect());
            urls.iter()
                .flat_map(|url| state.feeds.get(url).map_or(&[][..], |f| &f.items[..]))
                .filter(|item| !state.marks.read.contains_key(&item.key) && item.time() <= before)
                .map(|item| item.key.clone())
                .collect()
        };
        if !keys.is_empty() {
            self.mark(&keys, &Mark { read: Some(true), ..Default::default() });
        }
        keys
    }

    /// `discover`: feed addresses for what was typed: the address itself if
    /// it is a feed, the feeds its page links to, else the usual places; a
    /// site with no feed but a list of links can be followed as a page.
    pub fn discover(&self, input: &str) -> Result<Vec<Candidate>, String> {
        let input = js::trim(input);
        let scheme = regex::Regex::new(r"(?i)^[a-z][a-z\d+.-]*://").unwrap();
        let typed = if scheme.is_match(input) { input.to_owned() } else { format!("https://{input}") };
        let url = url::Url::parse(&typed).map_err(|_| "Invalid URL".to_owned())?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("Feeds are web addresses (http or https).".into());
        }
        let url = url.to_string();
        let response = self.get(&url, &[]).map_err(|e| e.to_string())?;
        if !response.ok() {
            return Err(format!("The site answered {}.", response.status));
        }
        let body = response.text();
        let address = final_url(&response, &url);
        let newest = |feed: &ParsedFeed| feed.items.iter().filter_map(|i| i.published).max().filter(|t| *t > 0);
        if let Ok(feed) = parse::parse_feed(&body, &address) {
            return Ok(vec![Candidate { url: address, title: feed.title.clone(), page: false, updated: newest(&feed) }]);
        }
        let try_feed = |candidate: &str| -> Option<Candidate> {
            let answer = self.get(candidate, &[]).ok().filter(Response::ok)?;
            let address = final_url(&answer, candidate);
            let feed = parse::parse_feed(&answer.text(), &address).ok()?;
            Some(Candidate { url: address, title: feed.title.clone(), page: false, updated: newest(&feed) })
        };
        let advertised: Vec<String> = parse::discover_feeds(&body, &address).into_iter().take(6).collect();
        let mut found: Vec<Candidate> = Vec::new();
        let results: Vec<Option<Candidate>> = std::thread::scope(|scope| {
            let handles: Vec<_> = advertised.iter().map(|candidate| scope.spawn(|| try_feed(candidate))).collect();
            handles.into_iter().map(|h| h.join().ok().flatten()).collect()
        });
        for candidate in results.into_iter().flatten() {
            if !found.iter().any(|f| f.url == candidate.url) {
                found.push(candidate);
            }
        }
        found.sort_by_key(|c| advertised.iter().position(|a| *a == c.url).map_or(-1, |p| p as i64));
        if found.is_empty() {
            let base = url::Url::parse(&address).ok();
            for suffix in parse::COMMON_FEED_PATHS {
                let Some(candidate) = base.as_ref().and_then(|b| b.join(suffix).ok()) else { continue };
                if let Some(feed) = try_feed(candidate.as_str()) {
                    found.push(feed);
                    break;
                }
            }
        }
        if found.is_empty() && parse::page_links(&body, &address).len() >= 3 {
            let title = parse::page_title(&body);
            found.push(Candidate {
                title: if title.is_empty() { parse::hostname(&address) } else { title },
                url: address,
                page: true,
                updated: None,
            });
        }
        Ok(found)
    }

    /// `search`: feeds and podcasts matching words, from Feedly's public
    /// feed search and Apple's podcast directory, together.
    pub fn search(&self, query: &str) -> Result<Vec<SearchResult>, String> {
        let words = js::trim(query);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let endpoints = &self.options.search;
        let encode = |pairs: &[(&str, &str)]| url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish();
        let feeds_url = format!("{}?{}", endpoints.feeds, encode(&[("query", words), ("count", "20"), ("locale", "en")]));
        let podcasts_url =
            format!("{}?{}", endpoints.podcasts, encode(&[("media", "podcast"), ("entity", "podcast"), ("limit", "8"), ("term", words)]));
        let json = |url: &str| -> Result<serde_json::Value, String> {
            let response = self.get(url, &[]).map_err(|e| e.to_string())?;
            if !response.ok() {
                return Err(format!("The directory answered {}.", response.status));
            }
            serde_json::from_str(&response.text()).map_err(|e| e.to_string())
        };
        let (feeds, podcasts) = std::thread::scope(|scope| {
            let feeds = scope.spawn(|| json(&feeds_url));
            let podcasts = scope.spawn(|| json(&podcasts_url));
            (feeds.join().unwrap_or_else(|_| Err("failed".into())), podcasts.join().unwrap_or_else(|_| Err("failed".into())))
        });
        if feeds.is_err() && podcasts.is_err() {
            return Err("Feed search is unavailable. Check your connection, or paste a site’s address.".into());
        }
        let mut results: Vec<SearchResult> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let site_key = regex::Regex::new(r"^https?://(www\.)?").unwrap();
        let mut add = |result: SearchResult| {
            let key = site_key.replace(&result.url, "").trim_end_matches('/').to_lowercase();
            let lower = result.url.to_ascii_lowercase();
            if !(lower.starts_with("http://") || lower.starts_with("https://")) || seen.contains(&key) {
                return;
            }
            seen.insert(key);
            results.push(result);
        };
        let number = |value: Option<&serde_json::Value>| value.and_then(serde_json::Value::as_f64).filter(|v| v.is_finite());
        let string = |value: Option<&serde_json::Value>| {
            value.and_then(serde_json::Value::as_str).map(js::trim).filter(|s| !s.is_empty()).map(str::to_owned)
        };
        let entries = |value: &Result<serde_json::Value, String>| -> Vec<serde_json::Value> {
            value.as_ref().ok().and_then(|v| v.get("results")).and_then(|r| r.as_array()).cloned().unwrap_or_default()
        };
        for entry in entries(&feeds) {
            let Some(id) = string(entry.get("feedId")).filter(|id| id.starts_with("feed/")) else { continue };
            let url = id[5..].to_owned();
            let updated = number(entry.get("lastUpdated")).or_else(|| number(entry.get("updated")));
            let mut result = SearchResult::new(&url, &string(entry.get("title")).unwrap_or_else(|| url.clone()), Source::Feedly);
            result.site = string(entry.get("website"));
            result.description = string(entry.get("description"));
            result.icon = string(entry.get("iconUrl")).or_else(|| string(entry.get("visualUrl")));
            result.subscribers = number(entry.get("subscribers")).filter(|s| *s != 0.);
            result.updated = updated.filter(|u| *u != 0.).map(|u| u as i64);
            result.dormant = entry.get("state").and_then(|s| s.as_str()) == Some("dormant");
            add(result);
        }
        for entry in entries(&podcasts) {
            let Some(url) = string(entry.get("feedUrl")) else { continue };
            let mut result = SearchResult::new(&url, &string(entry.get("collectionName")).unwrap_or_else(|| url.clone()), Source::Podcasts);
            result.podcast = true;
            result.description = string(entry.get("artistName"));
            result.icon = string(entry.get("artworkUrl100"));
            result.episodes = number(entry.get("trackCount")).filter(|n| *n != 0.);
            result.updated = string(entry.get("releaseDate")).and_then(|d| parse::parse_date(&d));
            add(result);
        }
        Ok(results)
    }

    /// `preview`: a feed's (or followed page's) newest items, fetched now,
    /// without subscribing.
    pub fn preview(&self, url: &str) -> Result<Preview, String> {
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err("Feeds are web addresses (http or https).".into());
        }
        let response = self.get(url, &[]).map_err(|e| e.to_string())?;
        if !response.ok() {
            return Err(format!("The feed answered {}.", response.status));
        }
        let (parsed, kind) = read(&response.text(), &final_url(&response, url), None).map_err(|e| e.0)?;
        let updated = parsed.items.iter().filter_map(|i| i.published).max().filter(|t| *t > 0);
        let mut items = parsed.items.clone();
        if kind != Kind::Page {
            items.sort_by(|a, b| b.published.unwrap_or(0).cmp(&a.published.unwrap_or(0)));
        }
        Ok(Preview {
            url: url.to_owned(),
            title: parsed.title,
            link: parsed.link,
            page: kind == Kind::Page,
            updated,
            items: items
                .into_iter()
                .take(6)
                .map(|i| PreviewItem { title: i.title, link: i.link, published: i.published.filter(|p| *p != 0) })
                .collect(),
        })
    }
}
