//! Search across chats (T3 Code's thread search, `ThreadSearch.ts`,
//! `messageSearchIndex.ts`, `threadSearch.ts` at `125b619`; behaviour only,
//! nothing copied): every chat's messages, including chats not loaded in
//! memory, indexed on a thread of its own.
//!
//! - **Built off the UI thread.** [`SearchIndex::open`] starts a thread that
//!   reads every stored chat (snapshot and journal, read only: the store's
//!   writer is never disturbed) one at a time, answering queries between
//!   chats, so the first results come before the whole store is read.
//! - **Updated as chats change.** The chat service hands it the chats that
//!   changed ([`ChatSource`], their messages shared, not copied); a message
//!   whose record is the same as before keeps its folded text, so a
//!   streaming reply re-folds itself alone.
//! - **What is searched:** user messages and replies (T3 searches the same),
//!   as plain text: a link is its label, a context chip its label, a wiki
//!   link its label or name. Case-insensitive, folding as T3 does (offsets
//!   kept; final sigma as sigma). A query is a phrase.
//! - **Ranking** (T3's `rankMessageMatches`, simplified): a whole-word match
//!   above a word start above a match inside a word; then how many messages
//!   match at that quality; then the newest message. One hit per chat, its
//!   best message, with a snippet: up to 240 characters starting a few
//!   words before the match, whitespace collapsed, emphasis and code marks
//!   out (T3's `buildSearchSnippet`).
//! - **Titles** match too; a chat whose title matches comes first, with no
//!   message (the list shows those as its own rows).

use crate::ThreadStore;
use chat_model::{ChatMessage, Millis, Role, ThreadRecord};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// Chats returned at most.
pub const RESULT_LIMIT: usize = 50;
/// T3's snippet length and lead.
const SNIPPET_LENGTH: usize = 240;
const SNIPPET_LEAD: usize = 24;

/// Lower case that keeps byte offsets (T3's `foldThreadSearchCase`): a
/// character whose lower case has another length stays as it is; final
/// sigma is sigma.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let mut lower = c.to_lowercase();
        match (lower.next(), lower.next()) {
            (Some('ς'), None) => out.push('σ'),
            (Some(l), None) if l.len_utf8() == c.len_utf8() => out.push(l),
            _ => out.push(c),
        }
    }
    out
}

/// Curly apostrophes match a straight one (T3 `31564dece`: iOS keyboards
/// type ’). Byte offsets can't survive folding them (‘ ’ are three bytes,
/// ' one), so matching maps the offsets back instead.
fn apostrophe(c: char) -> bool {
    matches!(c, '‘' | '’')
}

/// `text` with curly apostrophes made straight, and each of its bytes'
/// offset in `text` (with the end's last).
fn straighten(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (at, c) in text.char_indices() {
        let c = if apostrophe(c) { '\'' } else { c };
        offsets.extend(std::iter::repeat_n(at, c.len_utf8()));
        out.push(c);
    }
    offsets.push(text.len());
    (out, offsets)
}

/// Where `query` occurs in `text` (both folded with [`fold`]), without
/// overlaps, as byte ranges of `text`; a straight apostrophe and a curly
/// one match each other.
pub fn find_folded(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if !text.contains(apostrophe) && !query.contains(apostrophe) {
        return text.match_indices(query).map(|(at, m)| at..at + m.len()).collect();
    }
    let (text_straight, offsets) = straighten(text);
    let (query_straight, _) = straighten(query);
    text_straight.match_indices(&query_straight).map(|(at, m)| offsets[at]..offsets[at + m.len()]).collect()
}

/// A message as searched: links by their labels, chips by theirs.
pub fn plain_text(text: &str) -> String {
    static WIKI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[\[([^\]|#\n]+)(?:#[^\]|\n]*)?(?:\|([^\]\n]*))?\]\]").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[([^\]\n]*)\]\([^)\s]*\)").unwrap());
    if !text.contains('[') {
        return text.to_owned();
    }
    let text = WIKI.replace_all(text, |c: &regex::Captures| match c.get(2).map(|m| m.as_str()).filter(|l| !l.trim().is_empty()) {
        Some(label) => label.to_owned(),
        None => c[1].rsplit('/').next().unwrap_or(&c[1]).to_owned(),
    });
    LINK.replace_all(&text, "$1").into_owned()
}

/// A loaded chat, as the index takes it: its messages shared with the engine.
#[derive(Clone, Debug)]
pub struct ChatSource {
    pub id: String,
    pub title: String,
    /// When it was last active (ranks chats whose matches tie).
    pub active_at: Millis,
    /// An agent's chat: never listed (the chat list leaves them out).
    pub hidden: bool,
    pub messages: Vec<Arc<ChatMessage>>,
}

impl ChatSource {
    pub fn of(record: &ThreadRecord) -> ChatSource {
        ChatSource {
            id: record.meta.id.clone(),
            title: record.meta.title.clone(),
            active_at: record.last_activity(),
            hidden: record.meta.subagent_of.is_some(),
            messages: record.messages.clone(),
        }
    }
}

struct DocMessage {
    id: String,
    role: Role,
    at: Millis,
    /// The plain text, and folded (same byte offsets).
    text: String,
    folded: String,
    /// The engine's record it came from (a loaded chat), to reuse it while unchanged.
    source: Option<Arc<ChatMessage>>,
}

struct Doc {
    title: String,
    folded_title: String,
    active_at: Millis,
    hidden: bool,
    messages: Vec<DocMessage>,
}

fn doc_message(message: &ChatMessage, source: Option<Arc<ChatMessage>>) -> Option<DocMessage> {
    if message.text.trim().is_empty() {
        return None;
    }
    let text = plain_text(&message.text);
    let folded = fold(&text);
    Some(DocMessage { id: message.id.clone(), role: message.role, at: message.created_at, text, folded, source })
}

fn doc_of_record(record: &ThreadRecord) -> Doc {
    Doc {
        title: record.meta.title.clone(),
        folded_title: fold(&record.meta.title),
        active_at: record.last_activity(),
        hidden: record.meta.subagent_of.is_some(),
        messages: record.messages.iter().filter_map(|m| doc_message(m, None)).collect(),
    }
}

/// One chat a query found.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub thread: String,
    pub title: String,
    /// The message the snippet is from; `None`: the title matched.
    pub message: Option<String>,
    pub role: Option<Role>,
    pub snippet: String,
    /// Where the query is in the snippet (bytes).
    pub highlights: Vec<Range<usize>>,
    /// Messages matching at the best quality.
    pub hits: usize,
    /// When the message was written (or the chat last active).
    pub at: Millis,
    /// 3 a whole word, 2 a word's start, 1 inside a word.
    pub quality: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResults {
    pub query: String,
    pub hits: Vec<SearchHit>,
    /// The index was still reading the store: more may match.
    pub indexing: bool,
    pub millis: f64,
    pub messages: usize,
}

/// What the index holds (for the checks and the docs' measurements).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IndexStats {
    pub chats: usize,
    pub messages: usize,
    pub bytes: usize,
    pub ready: bool,
    /// Reading the whole store took this long (ms), once done.
    pub build_ms: f64,
}

type Reply = Box<dyn FnOnce(SearchResults) + Send>;

enum Job {
    Update(ChatSource),
    Remove(String),
    Query { key: &'static str, query: String, limit: usize, reply: Reply },
    Locate { message: String, reply: Box<dyn FnOnce(Option<String>) + Send> },
    Stats(Box<dyn FnOnce(IndexStats) + Send>),
    Stop,
}

/// The index's handle; clones share it. Dropping the last one stops its thread.
#[derive(Clone)]
pub struct SearchIndex {
    tx: Sender<Job>,
    shared: Arc<Shared>,
    _owner: Arc<Owner>,
}

struct Shared {
    ready: AtomicBool,
    /// Bumped whenever what's indexed changes.
    generation: AtomicU64,
    chats: AtomicUsize,
}

struct Owner(Sender<Job>);

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.0.send(Job::Stop);
    }
}

impl SearchIndex {
    /// Starts indexing `store`'s chats on a thread of its own.
    pub fn open(store: Arc<ThreadStore>) -> SearchIndex {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared { ready: AtomicBool::new(false), generation: AtomicU64::new(0), chats: AtomicUsize::new(0) });
        let worker = shared.clone();
        let _ = std::thread::Builder::new().name("chat-search".into()).spawn(move || run(store, rx, &worker));
        SearchIndex { tx: tx.clone(), shared, _owner: Arc::new(Owner(tx)) }
    }

    /// A chat changed (or was made): its messages replace what was indexed.
    pub fn update(&self, source: ChatSource) {
        let _ = self.tx.send(Job::Update(source));
    }

    pub fn remove(&self, id: &str) {
        let _ = self.tx.send(Job::Remove(id.to_owned()));
    }

    /// Searches; `reply` runs on the index's thread. A newer query with the
    /// same `key` before this one runs replaces it (its reply never runs).
    pub fn query(&self, key: &'static str, query: &str, limit: usize, reply: impl FnOnce(SearchResults) + Send + 'static) {
        let _ = self.tx.send(Job::Query { key, query: query.to_owned(), limit, reply: Box::new(reply) });
    }

    /// Searches and waits (a background task's; never the UI thread's).
    pub fn search_blocking(&self, query: &str, limit: usize, wait: Duration) -> Option<SearchResults> {
        let (tx, rx) = mpsc::channel();
        // A unique key: blocking searches never replace each other.
        self.query("blocking", query, limit, move |results| {
            let _ = tx.send(results);
        });
        rx.recv_timeout(wait).ok()
    }

    /// The chat a message is in (a link that names only the message).
    pub fn locate_blocking(&self, message: &str, wait: Duration) -> Option<String> {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(Job::Locate {
            message: message.to_owned(),
            reply: Box::new(move |thread| {
                let _ = tx.send(thread);
            }),
        });
        rx.recv_timeout(wait).ok().flatten()
    }

    pub fn stats_blocking(&self, wait: Duration) -> Option<IndexStats> {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(Job::Stats(Box::new(move |stats| {
            let _ = tx.send(stats);
        })));
        rx.recv_timeout(wait).ok()
    }

    /// Every stored chat has been read.
    pub fn ready(&self) -> bool {
        self.shared.ready.load(Ordering::SeqCst)
    }

    /// Changes whenever what's indexed does.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::SeqCst)
    }
}

fn run(store: Arc<ThreadStore>, rx: Receiver<Job>, shared: &Shared) {
    let started = Instant::now();
    let mut docs: HashMap<String, Doc> = HashMap::new();
    // Chats the service handed over: newer than what the store holds.
    let mut live: HashSet<String> = HashSet::new();
    let mut removed: HashSet<String> = HashSet::new();
    let mut pending: Vec<String> = store.ids();
    // Newest files first, so recent chats are searchable soonest.
    pending.sort_by_cached_key(|id| store.modified(id));
    let mut build_ms = 0.;
    let mut queries: Vec<(&'static str, String, usize, Reply)> = Vec::new();
    loop {
        // Everything waiting, without blocking while there's reading to do.
        let mut jobs = Vec::new();
        if pending.is_empty() && queries.is_empty() {
            match rx.recv() {
                Ok(job) => jobs.push(job),
                Err(_) => return,
            }
        }
        while let Ok(job) = rx.try_recv() {
            jobs.push(job);
        }
        for job in jobs {
            match job {
                Job::Update(source) => {
                    let old = docs.remove(&source.id);
                    let doc = refresh(old, source.clone());
                    removed.remove(&source.id);
                    live.insert(source.id.clone());
                    docs.insert(source.id, doc);
                    shared.generation.fetch_add(1, Ordering::SeqCst);
                }
                Job::Remove(id) => {
                    docs.remove(&id);
                    live.remove(&id);
                    removed.insert(id);
                    shared.generation.fetch_add(1, Ordering::SeqCst);
                }
                Job::Query { key, query, limit, reply } => {
                    // A newer query of the same caller replaces an older one.
                    if key != "blocking" {
                        queries.retain(|(k, ..)| *k != key);
                    }
                    queries.push((key, query, limit, reply));
                }
                Job::Locate { message, reply } => {
                    let found = docs.iter().find(|(_, d)| d.messages.iter().any(|m| m.id == message)).map(|(id, _)| id.clone());
                    reply(found);
                }
                Job::Stats(reply) => {
                    let messages = docs.values().map(|d| d.messages.len()).sum();
                    let bytes = docs.values().flat_map(|d| d.messages.iter()).map(|m| m.text.len()).sum();
                    reply(IndexStats { chats: docs.len(), messages, bytes, ready: pending.is_empty(), build_ms });
                }
                Job::Stop => return,
            }
        }
        shared.chats.store(docs.len(), Ordering::SeqCst);
        // Queries first: typing never waits for the whole store.
        for (_, query, limit, reply) in queries.drain(..) {
            let mut results = search(&docs, &query, limit);
            results.indexing = !pending.is_empty();
            reply(results);
        }
        if let Some(id) = pending.pop() {
            if !docs.contains_key(&id) && !live.contains(&id) && !removed.contains(&id) {
                match store.read(&id) {
                    Ok(mut record) => {
                        record.recover(chat_model::RECOVERED_REASON);
                        // Read under the file's id; the record's own is the one links name.
                        docs.insert(record.meta.id.clone(), doc_of_record(&record));
                        shared.generation.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(error) => log::debug!("chat search: {id}: {error}"),
                }
            }
            if pending.is_empty() {
                build_ms = started.elapsed().as_secs_f64() * 1000.;
                shared.ready.store(true, Ordering::SeqCst);
                shared.generation.fetch_add(1, Ordering::SeqCst);
                log::info!("chat search: indexed {} chats in {build_ms:.0} ms", docs.len());
            }
        } else if !shared.ready.load(Ordering::SeqCst) {
            shared.ready.store(true, Ordering::SeqCst);
        }
    }
}

/// A chat's new document, reusing each unchanged message's folded text.
fn refresh(old: Option<Doc>, source: ChatSource) -> Doc {
    let mut kept: HashMap<String, DocMessage> =
        old.map(|d| d.messages.into_iter().map(|m| (m.id.clone(), m)).collect()).unwrap_or_default();
    let messages = source
        .messages
        .iter()
        .filter_map(|message| {
            if let Some(previous) = kept.remove(&message.id)
                && previous.source.as_ref().is_some_and(|s| Arc::ptr_eq(s, message))
            {
                return Some(previous);
            }
            doc_message(message, Some(message.clone()))
        })
        .collect();
    Doc { folded_title: fold(&source.title), title: source.title, active_at: source.active_at, hidden: source.hidden, messages }
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// How well a match at `at` sits: 3 a whole word, 2 a word's start, 1 inside.
fn quality(text: &str, at: usize, len: usize) -> u8 {
    let before = text[..at].chars().next_back();
    let after = text[at + len..].chars().next();
    match (is_word(before), is_word(after)) {
        (false, false) => 3,
        (false, true) => 2,
        _ => 1,
    }
}

/// The best match in `folded`: its quality and offset.
fn best_match(folded: &str, query: &str) -> Option<(u8, usize)> {
    let mut best: Option<(u8, usize)> = None;
    for found in find_folded(folded, query) {
        let at = found.start;
        let q = quality(folded, at, found.len());
        if best.is_none_or(|(b, _)| q > b) {
            best = Some((q, at));
            if q == 3 {
                break;
            }
        }
    }
    best
}

/// Searches the documents (also used directly by tests).
fn search(docs: &HashMap<String, Doc>, query: &str, limit: usize) -> SearchResults {
    let started = Instant::now();
    let collapsed = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let folded = fold(&collapsed);
    let mut results = SearchResults { query: query.to_owned(), ..Default::default() };
    if folded.is_empty() {
        return results;
    }
    let mut titles: Vec<SearchHit> = Vec::new();
    let mut messages: Vec<SearchHit> = Vec::new();
    for (id, doc) in docs {
        if doc.hidden {
            continue;
        }
        results.messages += doc.messages.len();
        if let Some((q, _)) = best_match(&doc.folded_title, &folded) {
            titles.push(SearchHit {
                thread: id.clone(),
                title: doc.title.clone(),
                message: None,
                role: None,
                snippet: String::new(),
                highlights: Vec::new(),
                hits: 0,
                at: doc.active_at,
                quality: q,
            });
        }
        let mut best: Option<(u8, usize, &DocMessage)> = None;
        let mut hits = 0;
        for message in &doc.messages {
            let Some((q, at)) = best_match(&message.folded, &folded) else { continue };
            match best {
                Some((b, ..)) if q < b => {}
                Some((b, ..)) if q == b => {
                    hits += 1;
                    if message.at >= best.unwrap().2.at {
                        best = Some((q, at, message));
                    }
                }
                _ => {
                    hits = 1;
                    best = Some((q, at, message));
                }
            }
        }
        if let Some((q, at, message)) = best {
            let (snippet, highlights) = snippet(&message.text, at, &folded);
            messages.push(SearchHit {
                thread: id.clone(),
                title: doc.title.clone(),
                message: Some(message.id.clone()),
                role: Some(message.role),
                snippet,
                highlights,
                hits,
                at: message.at,
                quality: q,
            });
        }
    }
    let rank = |a: &SearchHit, b: &SearchHit| {
        b.quality.cmp(&a.quality).then(b.hits.cmp(&a.hits)).then(b.at.cmp(&a.at)).then(a.thread.cmp(&b.thread))
    };
    titles.sort_by(rank);
    messages.sort_by(rank);
    let shown: HashSet<String> = titles.iter().map(|t| t.thread.clone()).collect();
    // A chat whose title matches still carries its best message, for its snippet.
    for title in &mut titles {
        if let Some(m) = messages.iter().find(|m| m.thread == title.thread) {
            title.message = m.message.clone();
            title.role = m.role;
            title.snippet = m.snippet.clone();
            title.highlights = m.highlights.clone();
            title.hits = m.hits;
        }
    }
    results.hits = titles.into_iter().chain(messages.into_iter().filter(|m| !shown.contains(&m.thread))).take(limit).collect();
    results.millis = started.elapsed().as_secs_f64() * 1000.;
    results
}

/// T3's `buildSearchSnippet`: up to 240 characters from a few words before
/// the match, whitespace collapsed, emphasis and code marks out, ellipses
/// where cut; and where the query is in it.
pub fn snippet(text: &str, at: usize, folded_query: &str) -> (String, Vec<Range<usize>>) {
    let mut start = at;
    for _ in 0..SNIPPET_LEAD {
        match text[..start].char_indices().next_back() {
            Some((i, _)) => start = i,
            None => break,
        }
    }
    if start > 0
        && let Some(space) = text[start..at].find(char::is_whitespace)
    {
        start += space + text[start + space..].chars().next().map_or(1, char::len_utf8);
    }
    let mut raw_end = start;
    for (count, (i, c)) in text[start..].char_indices().enumerate() {
        if count >= SNIPPET_LENGTH * 2 {
            break;
        }
        raw_end = start + i + c.len_utf8();
    }
    let shown = text[start..raw_end].replace("**", "").replace('`', "");
    let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut_at = shown.char_indices().nth(SNIPPET_LENGTH - 2).map(|(i, _)| i);
    let body = &shown[..cut_at.unwrap_or(shown.len())];
    let cut = cut_at.is_some() || raw_end < text.len();
    let lead = if start > 0 { "…" } else { "" };
    let out = format!("{lead}{body}{}", if cut { "…" } else { "" });
    let folded = fold(&out);
    let highlights = if folded_query.is_empty() { Vec::new() } else { find_folded(&folded, folded_query) };
    (out, highlights)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(id: &str, title: &str, messages: &[(&str, &str, &str, i64)]) -> ThreadRecord {
        let messages: Vec<_> =
            messages.iter().map(|(mid, role, text, at)| json!({ "id": mid, "role": role, "text": text, "createdAt": at })).collect();
        serde_json::from_value(json!({
            "id": id, "vault": "/v", "title": title, "createdAt": 1, "updatedAt": 2, "settings": { "mode": "full-access" }, "status": "idle",
            "messages": messages, "activities": [], "turns": []
        }))
        .unwrap()
    }

    fn docs(records: &[ThreadRecord]) -> HashMap<String, Doc> {
        records.iter().map(|r| (r.meta.id.clone(), doc_of_record(r))).collect()
    }

    #[test]
    fn folding_keeps_offsets_and_matches_case_insensitively() {
        assert_eq!(fold("Garden İS ΣΟΦΟΣ"), "garden İs σοφοσ");
        assert_eq!(fold("İx").len(), "İx".len());
        let d = docs(&[record("a", "Plants", &[("m1", "user", "Water the FERNS weekly", 10)])]);
        let found = search(&d, "ferns", 10);
        assert_eq!(found.hits.len(), 1);
        assert_eq!(found.hits[0].message.as_deref(), Some("m1"));
        assert_eq!(&found.hits[0].snippet[found.hits[0].highlights[0].clone()], "FERNS");
    }

    #[test]
    fn links_and_chips_are_searched_by_their_labels() {
        let text = "See [the garden](brain-context://v1/note/note_ab) and [[Ideas/Orchard|orchard notes]] and [[Ideas/Pond]] at [site](https://x.invalid/hidden-path)";
        assert_eq!(plain_text(text), "See the garden and orchard notes and Pond at site");
        let d = docs(&[record("a", "T", &[("m1", "assistant", text, 10)])]);
        assert!(search(&d, "hidden-path", 10).hits.is_empty());
        assert_eq!(search(&d, "orchard notes", 10).hits.len(), 1);
    }

    #[test]
    fn whole_words_rank_above_word_starts_and_insides_then_counts_then_recency() {
        let d = docs(&[
            record("inside", "A", &[("a1", "user", "a trusty tool", 50)]),
            record("start", "B", &[("b1", "user", "rusty nails", 40)]),
            record("word", "C", &[("c1", "user", "learning rust today", 30)]),
            record("twice", "D", &[("d1", "user", "rust is fun", 10), ("d2", "assistant", "more rust here", 20)]),
        ]);
        let found = search(&d, "rust", 10);
        let order: Vec<&str> = found.hits.iter().map(|h| h.thread.as_str()).collect();
        assert_eq!(order, ["twice", "word", "start", "inside"]);
        // The newest message at the best quality is the one shown.
        assert_eq!(found.hits[0].message.as_deref(), Some("d2"));
        assert_eq!(found.hits[0].hits, 2);
    }

    #[test]
    fn titles_come_first_with_their_best_message_and_agents_chats_are_left_out() {
        let mut hidden = record("agent", "Rust agent", &[("x1", "assistant", "rust", 5)]);
        hidden.meta.subagent_of = serde_json::from_value(json!({ "thread": "word", "task": "t" })).ok();
        let d = docs(&[
            record("titled", "Rust notes", &[("t1", "user", "about rust", 1)]),
            record("word", "C", &[("c1", "user", "rust", 30)]),
            hidden,
        ]);
        let found = search(&d, "rust", 10);
        let order: Vec<(&str, Option<&str>)> = found.hits.iter().map(|h| (h.thread.as_str(), h.message.as_deref())).collect();
        assert_eq!(order, [("titled", Some("t1")), ("word", Some("c1"))]);
    }

    #[test]
    fn snippets_start_a_few_words_before_the_match_and_collapse_space() {
        let text = format!("{} the **important**   `word`\n\nis here {}", "lorem ipsum ".repeat(20), "tail ".repeat(100));
        let at = fold(&text).find("important").unwrap();
        let (snippet, highlights) = snippet(&text, at, "important");
        assert!(snippet.starts_with('…') && snippet.ends_with('…'), "{snippet}");
        assert!(snippet.contains("the important word is here"), "{snippet}");
        assert!(snippet.chars().count() <= SNIPPET_LENGTH + 1, "{}", snippet.chars().count());
        assert_eq!(&snippet[highlights[0].clone()], "important");
        let lead = &snippet[..highlights[0].start];
        assert!(lead.chars().count() <= SNIPPET_LEAD + 2, "{lead:?}");
    }

    #[test]
    fn updates_replace_a_chat_and_reuse_unchanged_messages() {
        let root = std::env::temp_dir().join(format!("chat-search-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = Arc::new(ThreadStore::open(&root, "/v").unwrap());
        store.snapshot(&record("disk", "On disk", &[("d1", "user", "the stored apricot", 5)])).unwrap();
        let index = SearchIndex::open(store);
        let wait = Duration::from_secs(5);
        let first = index.search_blocking("apricot", 10, wait).unwrap();
        // Asked at once, it answers before reading the store, and says so.
        assert!(first.indexing || first.hits.len() == 1, "{first:?}");
        while !index.ready() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let found = index.search_blocking("apricot", 10, wait).unwrap();
        assert!(!found.indexing);
        // Read from the store while not loaded anywhere.
        assert_eq!(found.hits.iter().map(|h| h.thread.as_str()).collect::<Vec<_>>(), ["disk"]);
        let mut live = record("live", "Live", &[("l1", "user", "first words", 1)]);
        index.update(ChatSource::of(&live));
        assert!(index.search_blocking("apricot", 10, wait).unwrap().hits.iter().all(|h| h.thread != "live"));
        let reply: Arc<ChatMessage> = Arc::new(
            serde_json::from_value(json!({ "id": "l2", "role": "assistant", "text": "an apricot tree", "createdAt": 2 })).unwrap(),
        );
        live.messages.push(reply);
        index.update(ChatSource::of(&live));
        let found = index.search_blocking("apricot", 10, wait).unwrap();
        assert_eq!(found.hits.len(), 2);
        assert_eq!(index.locate_blocking("l2", wait).as_deref(), Some("live"));
        index.remove("disk");
        let found = index.search_blocking("apricot", 10, wait).unwrap();
        assert_eq!(found.hits.iter().map(|h| h.thread.as_str()).collect::<Vec<_>>(), ["live"]);
        let stats = index.stats_blocking(wait).unwrap();
        assert!(stats.ready && stats.chats == 1 && stats.messages == 2, "{stats:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The index on a big store: many chats and one of 1,000 turns. Prints
    /// the timings (`cargo test -p chat_store --release -- --ignored --nocapture big_store`).
    #[test]
    #[ignore]
    fn big_store() {
        let root = std::env::temp_dir().join(format!("chat-search-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = Arc::new(ThreadStore::open(&root, "/v").unwrap());
        let paragraph = "The garden note links to several ideas, and each one grows from the index note. A paragraph long enough to wrap twice across the chat column, so lines are shaped at the row's width like a real reply would be.";
        let make = |id: String, turns: usize| {
            let mut messages = Vec::new();
            for n in 0..turns {
                messages.push((format!("{id}-u{n}"), "user", format!("Question {n} about the {id} orchard"), n as i64 * 2));
                messages.push((
                    format!("{id}-a{n}"),
                    "assistant",
                    format!("## Turn {n}\n\n{paragraph}\n\n- First point\n- Second point with `code`\n\n{}", paragraph.repeat(6)),
                    n as i64 * 2 + 1,
                ));
            }
            let borrowed: Vec<(&str, &str, &str, i64)> = messages.iter().map(|(a, b, c, d)| (a.as_str(), *b, c.as_str(), *d)).collect();
            record(&id, &format!("Chat {id}"), &borrowed)
        };
        let started = Instant::now();
        store.snapshot(&make("big".into(), 1000)).unwrap();
        for n in 0..300 {
            store.snapshot(&make(format!("c{n}"), 40)).unwrap();
        }
        store.snapshot(&make("zebra".into(), 3)).unwrap();
        println!("wrote the store in {:.0} ms", started.elapsed().as_secs_f64() * 1000.);
        let index = SearchIndex::open(store);
        let first = index.search_blocking("zebra orchard", 10, Duration::from_secs(60)).unwrap();
        println!("first answer while indexing: {} hits, indexing {}, {:.1} ms", first.hits.len(), first.indexing, first.millis);
        while !index.ready() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let stats = index.stats_blocking(Duration::from_secs(5)).unwrap();
        println!(
            "indexed {} chats, {} messages, {:.1} MB in {:.0} ms",
            stats.chats,
            stats.messages,
            stats.bytes as f64 / 1e6,
            stats.build_ms
        );
        for query in ["zebra orchard", "garden", "g", "wrap twice", "nothing like this"] {
            let found = index.search_blocking(query, RESULT_LIMIT, Duration::from_secs(10)).unwrap();
            println!("{query:?}: {} chats in {:.1} ms over {} messages", found.hits.len(), found.millis, found.messages);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn straight_and_curly_apostrophes_match() {
        assert_eq!(find_folded("don't don’t", "don’t"), vec![0..5, 6..13]);
        assert_eq!(find_folded(&fold("İ don‘t"), "don't"), vec![3..10]);
        assert_eq!(find_folded("garden garden", "den"), vec![3..6, 10..13]);
        assert!(find_folded("abc", "").is_empty());
    }
}
