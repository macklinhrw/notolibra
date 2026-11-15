//! The feed service against a local server (`tests/feeds.test.ts`'s
//! feed service and discovery cases, plus the limits): fetching, the cache
//! on disk, 304 answers, new items keeping marks, errors, mark all,
//! discovery, directory search, previews, following a page, and the
//! conditional requests, redirects, timeouts and size limit.

use feeds::net::{Net, Ureq};
use feeds::service::{Candidate, FeedService, Filter, Mark, Options, Query, SearchEndpoints, SearchResult, Source};
use feeds::testing::{Reply, Server};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn rss(items: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel><title>Example &amp; Co</title><link>/</link><description>Notes from &lt;b&gt;Example&lt;/b&gt;</description>{items}</channel></rss>"#
    )
}
const FIRST: &str = r#"<item><title>First post</title><link>/posts/1</link><guid isPermaLink="false">post-1</guid><pubDate>Sat, 26 Sep 2026 10:00:00 GMT</pubDate>
  <dc:creator>Ada</dc:creator><description>Short &lt;em&gt;summary&lt;/em&gt;</description><content:encoded><![CDATA[<p>Full <a href="/about">text</a></p><img src="/a.png">]]></content:encoded></item>"#;
const EPISODE: &str = r#"<item><title>Episode 2026</title><link>/ep</link><pubDate>Sun, 27 Sep 2026 08:00:00 +0000</pubDate>
  <enclosure url="https://cdn.example.com/ep.mp3" type="audio/mpeg" length="1234"/><itunes:image href="https://example.com/cover.jpg"/></item>"#;

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("notolibra-feeds-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn service(
    directory: &std::path::Path,
    clock: Arc<AtomicI64>,
    changed: Arc<AtomicUsize>,
    search: Option<SearchEndpoints>,
    timeout: Duration,
) -> Arc<FeedService> {
    let net: Arc<dyn Net> = Arc::new(Ureq::new("Notolibra test", timeout));
    FeedService::open(Options {
        directory: directory.to_owned(),
        net,
        emit: Arc::new(move || {
            changed.fetch_add(1, Ordering::Relaxed);
        }),
        now: Arc::new(move || clock.load(Ordering::Relaxed)),
        search: search.unwrap_or_default(),
    })
}

fn utc(y: i32, m: u32, d: u32, h: u32) -> i64 {
    chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap().and_utc().timestamp_millis()
}

fn titles(items: &[feeds::service::ListItem]) -> Vec<String> {
    items.iter().map(|i| i.title.clone()).collect()
}

#[test]
fn fetches_caches_answers_conditionally_keeps_marks_and_finds_feeds() {
    let body = Arc::new(Mutex::new(rss(FIRST)));
    let feed_body = body.clone();
    let server = Server::start(move |request| match request.path() {
        "/feed.xml" => {
            let current = feed_body.lock().unwrap().clone();
            if request.header("if-none-match") == Some("\"v1\"") && current == rss(FIRST) {
                return Reply::not_modified();
            }
            let tag = if current == rss(FIRST) { "\"v1\"" } else { "\"v2\"" };
            Reply::ok("application/rss+xml", current).with_header("etag", tag)
        }
        "/" => Reply::ok("text/html", r#"<html><head><link rel="alternate" type="application/rss+xml" href="/feed.xml"></head></html>"#),
        "/broken" => Reply::new(500, "text/plain", "nope"),
        _ => Reply::missing(),
    });
    let origin = server.origin();
    let feed = format!("{origin}/feed.xml");
    let directory = temp("service");
    let clock = Arc::new(AtomicI64::new(feeds::service::now_ms()));
    let changed = Arc::new(AtomicUsize::new(0));
    let feeds = service(&directory, clock.clone(), changed.clone(), None, Duration::from_secs(20));
    let due = feeds.sync(&[
        (feed.clone(), "Example".into()),
        (format!("{origin}/broken"), "Broken".into()),
        ("file:///etc/hosts".into(), "Local".into()),
    ]);
    assert_eq!(due.len(), 2, "only web addresses are followed");
    feeds.refresh(None);
    let list = feeds.list(&Query { feeds: None, filter: Filter::Unread, limit: None });
    assert_eq!(titles(&list.items), ["First post"]);
    assert_eq!((list.feeds[0].unread, list.feeds[0].link.as_deref()), (1, Some(format!("{origin}/").as_str())));
    assert_eq!(list.feeds[1].error.as_deref(), Some("The feed answered 500 Internal Server Error."));
    assert!(changed.load(Ordering::Relaxed) > 0);
    let key = list.items[0].key.clone();
    assert_eq!(key.len(), 20);
    let article = feeds.article(&key).unwrap();
    assert_eq!(article.content.as_deref(), Some(r#"<p>Full <a href="/about">text</a></p><img src="/a.png">"#));
    assert_eq!(article.item.link, Some(format!("{origin}/posts/1")));
    feeds.mark(
        std::slice::from_ref(&key),
        &Mark { read: Some(true), starred: Some(true), saved: Some(Some("Feeds/Example/First post.md".into())) },
    );
    assert!(feeds.list(&Query { feeds: None, filter: Filter::Unread, limit: None }).items.is_empty());
    let starred = feeds.list(&Query { feeds: None, filter: Filter::Starred, limit: None }).items;
    assert_eq!((starred[0].read, starred[0].starred, starred[0].saved.as_deref()), (true, true, Some("Feeds/Example/First post.md")));

    // Unchanged feeds answer 304; new items arrive and old ones keep their marks.
    feeds.refresh(Some(std::slice::from_ref(&feed)));
    let asked: Vec<_> = server.requests().into_iter().filter(|r| r.path() == "/feed.xml").collect();
    assert_eq!(asked.last().unwrap().header("if-none-match"), Some("\"v1\""));
    assert_eq!(feeds.list(&Query { feeds: None, filter: Filter::All, limit: None }).items.len(), 1, "a 304 keeps the items");
    *body.lock().unwrap() = rss(&format!("{FIRST}{EPISODE}"));
    feeds.refresh(Some(std::slice::from_ref(&feed)));
    let list = feeds.list(&Query { feeds: None, filter: Filter::All, limit: None });
    assert_eq!(
        list.items.iter().map(|i| (i.title.as_str(), i.read, i.audio)).collect::<Vec<_>>(),
        [("Episode 2026", false, true), ("First post", true, false)]
    );
    let marked = feeds.mark_all(None, feeds::service::now_ms());
    assert_eq!(marked.len(), 1);
    assert!(feeds.list(&Query { feeds: None, filter: Filter::Unread, limit: None }).items.is_empty());
    // Undo puts them back.
    feeds.mark(&marked, &Mark { read: Some(false), ..Default::default() });
    assert_eq!(feeds.list(&Query { feeds: None, filter: Filter::Unread, limit: None }).items.len(), 1);

    // A new service reads the cache and marks from disk.
    let again = service(&directory, clock.clone(), Arc::default(), None, Duration::from_secs(20));
    again.sync(&[(feed.clone(), "Example".into())]);
    assert_eq!(titles(&again.list(&Query { feeds: None, filter: Filter::Starred, limit: None }).items), ["First post"]);
    assert!(again.stale().is_empty(), "checked moments ago");
    clock.fetch_add(31 * 60_000, Ordering::Relaxed);
    assert_eq!(again.stale(), [feed.clone()], "due after half an hour");

    // Found feeds carry their newest post's date.
    let found = vec![Candidate { url: feed.clone(), title: "Example & Co".into(), page: false, updated: Some(utc(2026, 9, 27, 8)) }];
    assert_eq!(feeds.discover(&format!("{origin}/")).unwrap(), found);
    assert_eq!(feeds.discover(&feed).unwrap(), found);
    assert_eq!(feeds.discover("file:///etc/hosts").unwrap_err(), "Feeds are web addresses (http or https).");
    let _ = std::fs::remove_dir_all(&directory);
}

fn essays(extra: &str) -> String {
    format!(
        r#"<html><head><title>Essays</title></head><body><nav><a href="/">Home</a><a href="/about.html">About the author</a></nav>
    {extra}<a href="powerful.html">Making Startups Powerful</a><br><a href="greatwork.html">How to Do Great Work</a><a href="greatwork.html#top">How to Do Great Work</a>
    <a href="https://elsewhere.example/x">Somewhere else entirely</a><a href="rss.html">RSS</a><a href="kids.html"><font size=2>Having Kids</font></a><footer><a href="/terms.html">Terms of use here</a></footer></body></html>"#
    )
}

#[test]
fn follows_a_page_without_a_feed_and_searches_the_directories() {
    let page = Arc::new(Mutex::new(essays("")));
    let (served, origin_cell) = (page.clone(), Arc::new(Mutex::new(String::new())));
    let origin_for_routes = origin_cell.clone();
    let server = Server::start(move |request| {
        let origin = origin_for_routes.lock().unwrap().clone();
        match request.path() {
            "/articles.html" => Reply::ok("text/html", served.lock().unwrap().clone()),
            "/feeds" => Reply::ok(
                "application/json",
                serde_json::json!({ "results": [
                    { "feedId": "feed/http://www.old.example/pgessays.rss", "title": "Paul Graham: Essays", "website": "http://www.paulgraham.com/", "subscribers": 49930, "lastUpdated": utc(2023, 10, 18, 0), "state": "dormant", "iconUrl": "https://img.example/i.png" },
                    { "feedId": format!("feed/{origin}/articles.html"), "title": "Duplicate of the page" },
                    { "feedId": "user/123/category/global.all", "title": "Not a feed" }
                ]})
                .to_string(),
            ),
            "/podcasts" => {
                assert_eq!(request.query("term").as_deref(), Some("paul graham"));
                Reply::ok("application/json", serde_json::json!({ "results": [{ "collectionName": "Founders", "artistName": "David Senra", "feedUrl": "https://pod.example/rss", "artworkUrl100": "https://img.example/p.jpg", "trackCount": 400, "releaseDate": "2026-09-20T00:00:00Z" }, { "collectionName": "No feed" }] }).to_string())
            }
            _ => Reply::missing(),
        }
    });
    let origin = server.origin();
    *origin_cell.lock().unwrap() = origin.clone();
    let address = format!("{origin}/articles.html");
    let clock = Arc::new(AtomicI64::new(utc(2026, 9, 28, 9)));
    let endpoints = SearchEndpoints { feeds: format!("{origin}/feeds"), podcasts: format!("{origin}/podcasts") };
    let directory = temp("page");
    let feeds = service(&directory, clock.clone(), Arc::default(), Some(endpoints), Duration::from_secs(20));
    assert_eq!(feeds.discover(&address).unwrap(), [Candidate { url: address.clone(), title: "Essays".into(), page: true, updated: None }]);
    let preview = feeds.preview(&address).unwrap();
    assert!(preview.page);
    assert_eq!(
        preview.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        ["Making Startups Powerful", "How to Do Great Work", "Having Kids"]
    );

    feeds.sync(&[(address.clone(), "Paul Graham".into())]);
    feeds.refresh(None);
    let list = feeds.list(&Query { feeds: None, filter: Filter::All, limit: None });
    assert_eq!(
        list.items.iter().map(|i| (i.title.as_str(), i.read)).collect::<Vec<_>>(),
        [("Making Startups Powerful", false), ("How to Do Great Work", false), ("Having Kids", false)]
    );
    assert_eq!(list.feeds[0].unread, 3);
    *page.lock().unwrap() = essays(r#"<a href="newest.html">A Brand New Essay</a>"#);
    clock.fetch_add(60_000, Ordering::Relaxed);
    feeds.refresh(None);
    let list = feeds.list(&Query { feeds: None, filter: Filter::Unread, limit: None });
    assert_eq!(titles(&list.items), ["A Brand New Essay", "Making Startups Powerful", "How to Do Great Work", "Having Kids"]);
    let article = feeds.article(&list.items[0].key).unwrap();
    assert_eq!((article.item.link, article.item.summary.as_str()), (Some(format!("{origin}/newest.html")), ""));

    let results = feeds.search("paul graham").unwrap();
    let mut old = SearchResult::new("http://www.old.example/pgessays.rss", "Paul Graham: Essays", Source::Feedly);
    old.site = Some("http://www.paulgraham.com/".into());
    old.icon = Some("https://img.example/i.png".into());
    old.subscribers = Some(49930.);
    old.updated = Some(utc(2023, 10, 18, 0));
    old.dormant = true;
    let duplicate = SearchResult::new(&address, "Duplicate of the page", Source::Feedly);
    let mut founders = SearchResult::new("https://pod.example/rss", "Founders", Source::Podcasts);
    founders.podcast = true;
    founders.description = Some("David Senra".into());
    founders.icon = Some("https://img.example/p.jpg".into());
    founders.episodes = Some(400.);
    founders.updated = Some(utc(2026, 9, 20, 0));
    assert_eq!(results, [old, duplicate, founders]);
    assert!(feeds.search("   ").unwrap().is_empty());
    assert_eq!(feeds.preview("file:///etc/hosts").unwrap_err(), "Feeds are web addresses (http or https).");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn clears_the_read_marks_that_following_a_page_used_to_add() {
    let server =
        Server::start(|request| if request.path() == "/articles.html" { Reply::ok("text/html", essays("")) } else { Reply::missing() });
    let url = format!("{}/articles.html", server.origin());
    let directory = temp("marks");
    let clock = Arc::new(AtomicI64::new(utc(2026, 9, 28, 9)));
    let first = service(&directory, clock.clone(), Arc::default(), None, Duration::from_secs(20));
    first.sync(&[(url.clone(), "Paul Graham".into())]);
    first.refresh(None);
    drop(first);
    // The marks 0.2.209 left: every link read at the first fetch; one essay genuinely read a minute later.
    let file =
        std::fs::read_dir(&directory).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("feed-")).unwrap().path();
    let stored: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let items = stored["items"].as_array().unwrap();
    let first_added = items[0]["added"].as_i64().unwrap();
    let mut read = serde_json::Map::new();
    for item in items {
        read.insert(item["key"].as_str().unwrap().into(), first_added.into());
    }
    read.insert(items[1]["key"].as_str().unwrap().into(), (first_added + 60_000).into());
    std::fs::write(directory.join("marks.json"), serde_json::json!({ "read": read, "starred": {}, "saved": {} }).to_string()).unwrap();
    let reopened = service(&directory, clock, Arc::default(), None, Duration::from_secs(20));
    reopened.sync(&[(url, "Paul Graham".into())]);
    let list = reopened.list(&Query { feeds: None, filter: Filter::All, limit: None });
    assert_eq!(
        list.items.iter().map(|i| (i.title.as_str(), i.read)).collect::<Vec<_>>(),
        [("Making Startups Powerful", false), ("How to Do Great Work", true), ("Having Kids", false)]
    );
    let marks: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(directory.join("marks.json")).unwrap()).unwrap();
    assert_eq!(marks["read"].as_object().unwrap().keys().cloned().collect::<Vec<_>>(), [items[1]["key"].as_str().unwrap().to_owned()]);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn respects_the_limits_redirects_and_errors() {
    let items: String = (0..230)
        .map(|n| {
            format!(
                "<item><title>Post {n}</title><link>/p/{n}</link><pubDate>{}</pubDate></item>",
                chrono::DateTime::from_timestamp_millis(utc(2026, 1, 1, 0) + n * 3_600_000).unwrap().to_rfc2822()
            )
        })
        .collect();
    let many = rss(&items);
    let modified_seen = Arc::new(Mutex::new(Vec::new()));
    let seen = modified_seen.clone();
    let server = Server::start(move |request| match request.path() {
        "/many.xml" => Reply::ok("application/rss+xml", many.clone()),
        "/moved" => Reply::redirect("/new/feed.xml"),
        "/new/feed.xml" => Reply::ok("application/rss+xml", rss(FIRST)),
        "/huge.xml" => Reply::ok("application/rss+xml", vec![b' '; 9 * 1024 * 1024]),
        "/slow.xml" => Reply::ok("application/rss+xml", rss(FIRST)).delayed(Duration::from_millis(1500)),
        "/broken.xml" => Reply::ok("application/rss+xml", "<rss><channel><item><title>Cut</item></channel></rss>"),
        "/page-gone.html" => Reply::ok("text/html", "<html><body><p>Nothing</p></body></html>"),
        "/dated.xml" => {
            seen.lock().unwrap().push(request.header("if-modified-since").map(str::to_owned));
            if request.header("if-modified-since") == Some("Sat, 26 Sep 2026 10:00:00 GMT") {
                return Reply::not_modified();
            }
            Reply::ok("application/rss+xml", rss(FIRST)).with_header("last-modified", "Sat, 26 Sep 2026 10:00:00 GMT")
        }
        "/latin1.xml" => Reply::ok(
            "application/rss+xml; charset=ISO-8859-1",
            b"<rss><channel><title>Caf\xe9</title><item><title>\xc0 la carte</title><link>/x</link></item></channel></rss>".to_vec(),
        ),
        _ => Reply::missing(),
    });
    let origin = server.origin();
    let url = |path: &str| format!("{origin}{path}");
    let directory = temp("limits");
    let clock = Arc::new(AtomicI64::new(feeds::service::now_ms()));
    let feeds = service(&directory, clock, Arc::default(), None, Duration::from_millis(600));
    let paths = ["/many.xml", "/moved", "/huge.xml", "/slow.xml", "/broken.xml", "/dated.xml", "/latin1.xml"];
    feeds.sync(&paths.iter().map(|p| (url(p), p.to_string())).collect::<Vec<_>>());
    feeds.refresh(None);
    let status = |path: &str| {
        feeds.list(&Query { feeds: None, filter: Filter::All, limit: None }).feeds.into_iter().find(|f| f.url == url(path)).unwrap()
    };
    // The newest 200 are kept, plus starred ones.
    let many_items = feeds.list(&Query { feeds: Some(vec![url("/many.xml")]), filter: Filter::All, limit: Some(1000) });
    assert_eq!(many_items.total, 200);
    assert_eq!(many_items.items[0].title, "Post 229");
    // A redirect is followed, and relative links resolve against where the feed was found.
    let moved = feeds.list(&Query { feeds: Some(vec![url("/moved")]), filter: Filter::All, limit: None });
    assert_eq!(moved.items[0].link, Some(url("/posts/1")));
    assert_eq!(status("/huge.xml").error.as_deref(), Some("This feed is too large."));
    assert_eq!(status("/slow.xml").error.as_deref(), Some("The feed took too long to answer."));
    assert_eq!(status("/broken.xml").error.as_deref(), Some("This feed could not be read."));
    assert_eq!(status("/latin1.xml").title, "/latin1.xml");
    let latin = feeds.list(&Query { feeds: Some(vec![url("/latin1.xml")]), filter: Filter::All, limit: None });
    assert_eq!(latin.items[0].title, "À la carte");
    // Last-Modified comes back as If-Modified-Since, and a 304 changes nothing.
    feeds.refresh(Some(&[url("/dated.xml")]));
    assert_eq!(*modified_seen.lock().unwrap(), [None, Some("Sat, 26 Sep 2026 10:00:00 GMT".to_owned())]);
    assert!(status("/dated.xml").error.is_none());
    // A starred article outlives the cut.
    let oldest =
        feeds.list(&Query { feeds: Some(vec![url("/many.xml")]), filter: Filter::All, limit: Some(1000) }).items.last().unwrap().clone();
    feeds.mark(std::slice::from_ref(&oldest.key), &Mark { starred: Some(true), ..Default::default() });
    // An address that stops being a page to follow says so.
    let page = Server::start(|request| if request.path() == "/p.html" { Reply::ok("text/html", essays("")) } else { Reply::missing() });
    let address = format!("{}/p.html", page.origin());
    feeds.sync(&[(url("/many.xml"), "Many".into()), (address.clone(), "Page".into())]);
    feeds.refresh(None);
    assert!(
        feeds
            .list(&Query { feeds: Some(vec![url("/many.xml")]), filter: Filter::Starred, limit: None })
            .items
            .iter()
            .any(|i| i.key == oldest.key)
    );
    drop(page);
    let _ = std::fs::remove_dir_all(&directory);
}
